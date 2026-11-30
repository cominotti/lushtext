// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded process helpers for live visual proof orchestration.
//!
//! The live runner eventually starts PipeWire, WirePlumber, Mutter, capture
//! helpers, and LushText itself. This module keeps process supervision separate
//! from scenario expansion so tests can prove timeout cleanup and log caps
//! without requiring a compositor.

use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// Maximum combined stdout/stderr bytes retained for one supervised command.
///
/// Sixty-four KiB is enough for actionable headless setup diagnostics while
/// keeping CI artifacts and automation-client summaries away from unbounded
/// toolkit or renderer logs.
///
/// Kind: cap; a power of two, rounded down.
pub(crate) const MAX_LOG_BYTES: usize = 64 * 1024;

/// Termination classification of a supervised child command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProcessExit {
    /// Process exited normally with a numeric exit code.
    Exited(i32),
    /// Process was terminated by an external signal before timeout.
    TerminatedBySignal,
    /// Process exceeded its deadline and was killed.
    TimedOut,
}

impl ProcessExit {
    /// Return whether the child exited normally with status 0.
    pub(crate) const fn is_success(self) -> bool {
        matches!(self, Self::Exited(0))
    }

    /// Return whether the child timed out and was killed.
    pub(crate) const fn is_timed_out(self) -> bool {
        matches!(self, Self::TimedOut)
    }

    /// Numeric exit code when the process exited normally before timeout.
    pub(crate) const fn exit_code(self) -> Option<i32> {
        match self {
            Self::Exited(code) => Some(code),
            Self::TerminatedBySignal | Self::TimedOut => None,
        }
    }
}

/// Result of a command that was supervised through the bounded log path.
#[derive(Debug)]
pub(crate) struct LoggedCommandResult {
    /// How the child process terminated.
    pub(crate) exit: ProcessExit,
    /// Bytes intentionally omitted after `MAX_LOG_BYTES`.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "asserted by process unit tests on LoggedCommandResult"
        )
    )]
    pub(crate) truncated_bytes: usize,
}

#[derive(Debug)]
struct ChildLogReaders {
    stdout_reader: Option<thread::JoinHandle<Result<(), String>>>,
    stderr_reader: Option<thread::JoinHandle<Result<(), String>>>,
}

impl ChildLogReaders {
    fn join_all(self) -> Result<(), String> {
        join_reader(self.stdout_reader)?;
        join_reader(self.stderr_reader)
    }
}

/// Long-running child process with stdout/stderr redirected to one log file.
#[derive(Debug)]
pub(crate) struct LoggedChild {
    child: Child,
    log_path: PathBuf,
    log: Arc<Mutex<BoundedLog<File>>>,
    log_readers: Option<ChildLogReaders>,
}

impl LoggedChild {
    /// Return the child process id.
    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    /// Return whether the child has already exited.
    pub(crate) fn has_exited(&mut self) -> Result<bool, String> {
        let exited = self
            .child
            .try_wait()
            .map(|status| status.is_some())
            .map_err(|error| format!("cannot poll child process: {error}"))?;
        if exited {
            self.finish_logging()?;
        }
        Ok(exited)
    }

    /// Wait briefly for natural child exit without forcing cleanup.
    pub(crate) fn wait_for_exit(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<ProcessExit>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self
                .child
                .try_wait()
                .map_err(|error| format!("cannot poll child process: {error}"))?
            {
                self.finish_logging()?;
                let exit = status
                    .code()
                    .map_or(ProcessExit::TerminatedBySignal, ProcessExit::Exited);
                return Ok(Some(exit));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait for the child to finish, killing it if the timeout expires.
    pub(crate) fn terminate(&mut self, timeout: Duration) -> Result<(), String> {
        if self.has_exited()? {
            return Ok(());
        }
        self.request_termination()?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.has_exited()? {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.child
            .kill()
            .map_err(|error| format!("cannot kill child process {}: {error}", self.child.id()))?;
        self.child.wait().map_err(|error| {
            format!(
                "cannot reap killed child process {}: {error}",
                self.child.id()
            )
        })?;
        self.finish_logging()
    }

    #[cfg(unix)]
    fn request_termination(&mut self) -> Result<(), String> {
        let pid = self.child.id().to_string();
        let status = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .map_err(|error| format!("cannot send SIGTERM to child process {pid}: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            self.child
                .kill()
                .map_err(|error| format!("cannot kill child process {pid}: {error}"))
        }
    }

    #[cfg(not(unix))]
    fn request_termination(&mut self) -> Result<(), String> {
        self.child
            .kill()
            .map_err(|error| format!("cannot kill child process {}: {error}", self.child.id()))
    }

    fn finish_logging(&mut self) -> Result<(), String> {
        let Some(readers) = self.log_readers.take() else {
            return Ok(());
        };
        readers.join_all()?;
        let mut log = lock_log(&self.log, &self.log_path)?;
        log.finish()
            .map_err(|error| format!("cannot finish log {}: {error}", self.log_path.display()))?;
        drop(log);
        Ok(())
    }
}

impl Drop for LoggedChild {
    fn drop(&mut self) {
        let _ = self.terminate(Duration::from_millis(200));
    }
}

/// Start a long-running process with stdout/stderr redirected to a log file.
pub(crate) fn start_logged_child(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    log_path: &Path,
) -> Result<LoggedChild, String> {
    let parent = log_path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", log_path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create log dir {}: {error}", parent.display()))?;
    let file = File::create(log_path)
        .map_err(|error| format!("cannot create log {}: {error}", log_path.display()))?;
    let log = Arc::new(Mutex::new(BoundedLog::new(file)));
    let child = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(key, value)| (key, value)))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot launch {program}: {error}"))?;
    let mut child = child;
    let stdout_reader = child
        .stdout
        .take()
        .map(|stdout| spawn_log_reader(stdout, &log));
    let stderr_reader = child
        .stderr
        .take()
        .map(|stderr| spawn_log_reader(stderr, &log));
    Ok(LoggedChild {
        child,
        log_path: log_path.to_path_buf(),
        log,
        log_readers: Some(ChildLogReaders {
            stdout_reader,
            stderr_reader,
        }),
    })
}

/// Run one command to completion while bounding its combined stdout/stderr log.
pub(crate) fn run_logged_command(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    log_path: &Path,
    timeout: Duration,
) -> Result<LoggedCommandResult, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(key, value)| (key, value)));
    run_logged(command, log_path, timeout)
}

/// Run a prepared `command` to completion with bounded combined output
/// capture and a hard timeout (the form of [`run_logged_command`] for a
/// command another library built, such as a session stage).
pub(crate) fn run_logged(
    mut command: Command,
    log_path: &Path,
    timeout: Duration,
) -> Result<LoggedCommandResult, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let parent = log_path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", log_path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create log dir {}: {error}", parent.display()))?;
    let file = File::create(log_path)
        .map_err(|error| format!("cannot create log {}: {error}", log_path.display()))?;
    let log = Arc::new(Mutex::new(BoundedLog::new(file)));

    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot launch {program}: {error}"))?;

    let stdout_reader = child
        .stdout
        .take()
        .map(|stdout| spawn_log_reader(stdout, &log));
    let stderr_reader = child
        .stderr
        .take()
        .map(|stderr| spawn_log_reader(stderr, &log));

    let exit = wait_or_kill(&mut child, timeout)?;
    join_reader(stdout_reader)?;
    join_reader(stderr_reader)?;
    let truncated_bytes = {
        let mut log = lock_log(&log, log_path)?;
        log.finish()
            .map_err(|error| format!("cannot finish log {}: {error}", log_path.display()))?;
        log.truncated_bytes
    };

    Ok(LoggedCommandResult {
        exit,
        truncated_bytes,
    })
}

fn wait_or_kill(child: &mut std::process::Child, timeout: Duration) -> Result<ProcessExit, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("cannot poll child process: {error}"))?
        {
            return Ok(status
                .code()
                .map_or(ProcessExit::TerminatedBySignal, ProcessExit::Exited));
        }
        if Instant::now() >= deadline {
            child
                .kill()
                .map_err(|error| format!("cannot kill timed-out child process: {error}"))?;
            let _status = child
                .wait()
                .map_err(|error| format!("cannot reap timed-out child process: {error}"))?;
            return Ok(ProcessExit::TimedOut);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn spawn_log_reader<R>(
    reader: R,
    log: &Arc<Mutex<BoundedLog<File>>>,
) -> thread::JoinHandle<Result<(), String>>
where
    R: Read + Send + 'static,
{
    let log = Arc::clone(log);
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = [0u8; 4096];
        loop {
            let count = reader
                .read(&mut buffer)
                .map_err(|error| format!("cannot read process output: {error}"))?;
            if count == 0 {
                return Ok(());
            }
            let mut log = log
                .lock()
                .map_err(|_| "log writer mutex poisoned".to_string())?;
            log.write_chunk(&buffer[..count])
                .map_err(|error| format!("cannot write bounded process log: {error}"))?;
        }
    })
}

fn join_reader(handle: Option<thread::JoinHandle<Result<(), String>>>) -> Result<(), String> {
    if let Some(handle) = handle {
        handle
            .join()
            .map_err(|_| "process log reader panicked".to_string())??;
    }
    Ok(())
}

fn lock_log<'a>(
    log: &'a Arc<Mutex<BoundedLog<File>>>,
    log_path: &Path,
) -> Result<MutexGuard<'a, BoundedLog<File>>, String> {
    log.lock()
        .map_err(|_| format!("log writer poisoned for {}", log_path.display()))
}

#[derive(Debug)]
struct BoundedLog<W> {
    writer: W,
    written_bytes: usize,
    truncated_bytes: usize,
}

impl<W> BoundedLog<W>
where
    W: Write,
{
    fn new(writer: W) -> Self {
        Self {
            writer,
            written_bytes: 0,
            truncated_bytes: 0,
        }
    }

    fn write_chunk(&mut self, chunk: &[u8]) -> std::io::Result<()> {
        let remaining = MAX_LOG_BYTES.saturating_sub(self.written_bytes);
        let keep = chunk.len().min(remaining);
        if keep > 0 {
            self.writer.write_all(&chunk[..keep])?;
            self.written_bytes += keep;
        }
        self.truncated_bytes += chunk.len() - keep;
        Ok(())
    }

    fn finish(&mut self) -> std::io::Result<()> {
        if self.truncated_bytes > 0 {
            writeln!(
                self.writer,
                "\n[truncated {} additional log bytes]",
                self.truncated_bytes
            )?;
        }
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logged_command_preserves_exit_code_and_log_path() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("command.log");

        let result = run_logged_command(
            "/bin/sh",
            &["-c", "echo proof-log; exit 42"],
            &[],
            &log_path,
            Duration::from_secs(1),
        )
        .expect("logged command");

        assert_eq!(result.exit, ProcessExit::Exited(42));
        assert!(!result.exit.is_timed_out());
        assert!(
            fs::read_to_string(&log_path)
                .expect("log text")
                .contains("proof-log")
        );
    }

    #[test]
    fn logged_command_truncates_large_output() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("large.log");

        let result = run_logged_command(
            "/bin/sh",
            &["-c", "printf '%70000s' ''"],
            &[],
            &log_path,
            Duration::from_secs(1),
        )
        .expect("logged command");
        let log_size = usize::try_from(fs::metadata(&log_path).expect("log metadata").len())
            .expect("test log size fits usize");
        let log_text = fs::read_to_string(&log_path).expect("log text");

        assert_eq!(result.exit, ProcessExit::Exited(0));
        assert!(result.truncated_bytes > 0);
        assert!(log_size < 70_000);
        assert!(log_text.contains("[truncated "));
    }

    #[test]
    fn logged_command_kills_timed_out_child() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("timeout.log");

        let result = run_logged_command(
            "/bin/sh",
            &["-c", "echo started; sleep 5"],
            &[],
            &log_path,
            Duration::from_millis(20),
        )
        .expect("logged command");

        assert_eq!(result.exit, ProcessExit::TimedOut);
        assert!(result.exit.is_timed_out());
        assert!(!result.exit.is_success());
        assert!(
            fs::read_to_string(&log_path)
                .expect("log text")
                .contains("started")
        );
    }

    #[test]
    fn logged_child_redirects_output_and_reports_exit() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("child.log");

        let mut child = start_logged_child(
            "/bin/sh",
            &["-c", "echo child-ready; exit 7"],
            &[],
            &log_path,
        )
        .expect("logged child");
        let exit_code = child
            .wait_for_exit(Duration::from_secs(1))
            .expect("wait for child");

        assert_eq!(exit_code, Some(ProcessExit::Exited(7)));
        assert!(
            fs::read_to_string(&log_path)
                .expect("log text")
                .contains("child-ready")
        );
    }

    #[test]
    fn logged_child_terminate_kills_running_process() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("long-running.log");

        let mut child = start_logged_child(
            "/bin/sh",
            &["-c", "echo child-started; exec sleep 60"],
            &[],
            &log_path,
        )
        .expect("logged child");
        assert_eq!(
            child
                .wait_for_exit(Duration::from_millis(20))
                .expect("child should still run"),
            None
        );

        child
            .terminate(Duration::from_secs(1))
            .expect("terminate child");

        assert!(child.has_exited().expect("poll terminated child"));
        assert!(
            fs::read_to_string(&log_path)
                .expect("log text")
                .contains("child-started")
        );
    }

    #[test]
    fn logged_child_log_is_bounded() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("large-child.log");

        let mut child =
            start_logged_child("/bin/sh", &["-c", "printf '%70000s' ''"], &[], &log_path)
                .expect("logged child");
        let exit_code = child
            .wait_for_exit(Duration::from_secs(1))
            .expect("wait for child");
        let log_text = fs::read_to_string(&log_path).expect("log text");

        assert_eq!(exit_code, Some(ProcessExit::Exited(0)));
        assert!(fs::metadata(&log_path).expect("log metadata").len() < 70_000);
        assert!(log_text.contains("[truncated "));
    }

    #[test]
    fn logged_child_wait_for_exit_distinguishes_signal_from_timeout() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("signal-child.log");

        let mut child = start_logged_child("/bin/sh", &["-c", "kill -KILL $$"], &[], &log_path)
            .expect("logged child");
        let exit = child
            .wait_for_exit(Duration::from_secs(1))
            .expect("wait for signaled child");
        assert_eq!(exit, Some(ProcessExit::TerminatedBySignal));
    }

    #[test]
    fn logged_child_drop_terminates_running_process() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let log_path = tempdir.path().join("drop-child.log");

        let child = start_logged_child(
            "/bin/sh",
            &["-c", "echo started; exec sleep 60"],
            &[],
            &log_path,
        )
        .expect("logged child");
        let pid = child.id();
        drop(child);

        let proc_dir = PathBuf::from(format!("/proc/{pid}"));
        let still_running = proc_dir.exists()
            && !fs::read_to_string(proc_dir.join("stat")).is_ok_and(|stat| stat.contains(") Z "));
        if still_running {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
        assert!(
            !still_running,
            "dropping LoggedChild must terminate and reap child pid {pid}"
        );
    }
}
