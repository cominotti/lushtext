// SPDX-License-Identifier: MIT OR Apache-2.0

//! How a sample reads its command line, decided before anything touches GTK.
//!
//! A sample run without `--check` opens its interactive window on whatever
//! desktop session it is started from. So a request for help, or a flag the
//! sample does not know, must never fall through to that window: `--help`
//! and `-h` print the usage and exit `0`, and an unknown argument prints the
//! usage and exits `2`, both before GTK is initialized. A sample's own
//! measurement modes are named in its [`SampleFlags`]; their options are
//! accepted only beside a mode.

/// The measurement modes and their options one sample accepts, beside the
/// shared `--check`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SampleFlags {
    /// Flags that select a measurement mode (`--name` or `--name=value`).
    pub modes: &'static [&'static str],
    /// Flags that only modify a mode (`--name` or `--name=value`).
    pub options: &'static [&'static str],
}

impl SampleFlags {
    /// A sample with no measurement mode.
    pub const NONE: Self = Self {
        modes: &[],
        options: &[],
    };
}

/// What a sample's command line asks for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SampleRequest {
    /// Print the usage and exit `0`.
    Help,
    /// Run the probe headless (`--check`).
    Check,
    /// Run the named measurement mode.
    Mode(&'static str),
    /// No arguments: the interactive window.
    Interactive,
    /// An argument the sample does not know, or an option without its mode:
    /// print the usage and exit `2`.
    Unknown(String),
}

/// Parse an axiom id token such as `A9`, `a09`, or `109`.
#[must_use]
pub fn parse_axiom_id(token: &str) -> Option<crate::AxiomId> {
    let digits = token
        .strip_prefix('A')
        .or_else(|| token.strip_prefix('a'))
        .unwrap_or(token);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u16 = digits.parse().ok()?;
    (number > 0).then_some(crate::AxiomId::new(number))
}

/// Extract `--axiom <id>` / `--axiom=<id>` from `arguments`, returning the
/// parsed id (if present) and the remaining arguments.
///
/// # Errors
///
/// Returns a message when `--axiom` has a missing or unparseable value, or is
/// passed more than once.
pub fn extract_axiom_arg(
    arguments: &[String],
) -> Result<(Option<crate::AxiomId>, Vec<String>), String> {
    let mut axiom: Option<crate::AxiomId> = None;
    let mut rest = Vec::with_capacity(arguments.len());
    let mut index = 0;
    while index < arguments.len() {
        let arg = &arguments[index];
        if let Some(raw) = arg.strip_prefix("--axiom=") {
            if axiom.is_some() {
                return Err(String::from("duplicate --axiom argument"));
            }
            axiom = Some(parse_axiom_id(raw).ok_or_else(|| format!("invalid axiom id {raw:?}"))?);
            index += 1;
            continue;
        }
        if arg == "--axiom" {
            if axiom.is_some() {
                return Err(String::from("duplicate --axiom argument"));
            }
            let Some(raw) = arguments.get(index + 1) else {
                return Err(String::from("--axiom requires an id such as A9"));
            };
            axiom = Some(parse_axiom_id(raw).ok_or_else(|| format!("invalid axiom id {raw:?}"))?);
            index += 2;
            continue;
        }
        rest.push(arg.clone());
        index += 1;
    }
    Ok((axiom, rest))
}

fn flag_name(argument: &str) -> &str {
    argument.split_once('=').map_or(argument, |(name, _)| name)
}

/// Classify `arguments` (without the program name) against `flags`.
#[must_use]
pub fn classify_sample_args(arguments: &[String], flags: &SampleFlags) -> SampleRequest {
    if arguments.iter().any(|a| a == "--help" || a == "-h") {
        return SampleRequest::Help;
    }
    let mode = arguments
        .iter()
        .find_map(|a| flags.modes.iter().find(|m| **m == flag_name(a)).copied());
    let mut check = false;
    for argument in arguments {
        let name = flag_name(argument);
        let known = if name == "--check" {
            check = true;
            mode.is_none()
        } else {
            flags.modes.contains(&name) || (mode.is_some() && flags.options.contains(&name))
        };
        if !known {
            return SampleRequest::Unknown(argument.clone());
        }
    }
    match (mode, check) {
        (Some(mode), _) => SampleRequest::Mode(mode),
        (None, true) => SampleRequest::Check,
        (None, false) => SampleRequest::Interactive,
    }
}

/// The usage text of the sample `program` with `flags`.
#[must_use]
pub fn sample_usage(program: &str, flags: &SampleFlags) -> String {
    let mut text = format!(
        "usage: {program} --axiom <id> [--check | --help]\n\n  (no mode flag)  open the interactive window on the current desktop session\n  --axiom <id>    select an axiom (e.g. A9 or A109)\n  --check         run the probe and print its verdict; only inside a private headless\n                  session (`invowk cmd gtk-axioms sample --axiom <id> --check`)\n  -h, --help      print this text\n"
    );
    if !flags.modes.is_empty() {
        text.push_str(&format!(
            "\nmeasurement modes (headless only; see the sample's doc comment): {}\n",
            flags.modes.join(", ")
        ));
        if !flags.options.is_empty() {
            text.push_str(&format!("mode options: {}\n", flags.options.join(", ")));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAGS: SampleFlags = SampleFlags {
        modes: &["--derive"],
        options: &["--repetitions"],
    };

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn help_wins_over_everything_and_never_opens_the_window() {
        for list in [
            &["--help"][..],
            &["-h"],
            &["--check", "--help"],
            &["--derive", "-h"],
            &["--bogus", "--help"],
        ] {
            assert_eq!(
                classify_sample_args(&args(list), &FLAGS),
                SampleRequest::Help,
                "{list:?}"
            );
        }
    }

    #[test]
    fn unknown_arguments_are_refused() {
        assert_eq!(
            classify_sample_args(&args(&["--bogus"]), &SampleFlags::NONE),
            SampleRequest::Unknown("--bogus".into())
        );
        assert_eq!(
            classify_sample_args(&args(&["positional"]), &SampleFlags::NONE),
            SampleRequest::Unknown("positional".into())
        );
        // An option without its mode would otherwise reach the window.
        assert_eq!(
            classify_sample_args(&args(&["--repetitions=3"]), &FLAGS),
            SampleRequest::Unknown("--repetitions=3".into())
        );
        assert_eq!(
            classify_sample_args(&args(&["--derive", "--check"]), &FLAGS),
            SampleRequest::Unknown("--check".into())
        );
    }

    #[test]
    fn known_requests_are_classified() {
        assert_eq!(
            classify_sample_args(&[], &FLAGS),
            SampleRequest::Interactive
        );
        assert_eq!(
            classify_sample_args(&args(&["--check"]), &FLAGS),
            SampleRequest::Check
        );
        assert_eq!(
            classify_sample_args(&args(&["--derive=html:1", "--repetitions=2"]), &FLAGS),
            SampleRequest::Mode("--derive")
        );
    }

    #[test]
    fn parses_axiom_ids_and_extracts_flag() {
        assert_eq!(parse_axiom_id("A9"), Some(crate::AxiomId::new(9)));
        assert_eq!(parse_axiom_id("a09"), Some(crate::AxiomId::new(9)));
        assert_eq!(parse_axiom_id("109"), Some(crate::AxiomId::new(109)));
        assert_eq!(parse_axiom_id("A0"), None);
        assert_eq!(parse_axiom_id("bad"), None);

        assert_eq!(
            extract_axiom_arg(&args(&["--axiom", "A109", "--check"])),
            Ok((Some(crate::AxiomId::new(109)), args(&["--check"])))
        );
        assert_eq!(
            extract_axiom_arg(&args(&["--axiom=a69", "--derive-s-bg-highlight"])),
            Ok((
                Some(crate::AxiomId::new(69)),
                args(&["--derive-s-bg-highlight"])
            ))
        );
        assert!(extract_axiom_arg(&args(&["--axiom"])).is_err());
        assert!(extract_axiom_arg(&args(&["--axiom=bogus"])).is_err());
        assert!(extract_axiom_arg(&args(&["--axiom", "A1", "--axiom=A2"])).is_err());
    }
}
