// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for single-writer `.instance.lock` advisory locking.

use tempfile::TempDir;

use lushtext_services::filesystem::metadata;
use lushtext_services::persistence::app_data_leftovers::sweep_startup_leftovers;
use lushtext_services::persistence::format_upgrade;
use lushtext_services::persistence::instance_lock::{
    self, InstanceLockError, acquire, acquire_for_process,
};

#[test]
fn instance_lock_is_isolated_from_leftover_sweep_and_format_inventory() {
    let data = TempDir::new().expect("temp dir");
    let guard = acquire(data.path()).expect("acquire instance lock");

    let report = sweep_startup_leftovers(data.path());
    assert_eq!(report.removed, 0);
    assert!(metadata::exists(&instance_lock::lock_path(data.path())));

    let inventory = format_upgrade::scan(data.path());
    assert!(
        !inventory
            .items
            .iter()
            .any(|item| item.path.relative() == std::path::Path::new(".instance.lock"))
            && inventory.diagnostics.is_empty(),
        "instance lockfile must be excluded from format-upgrade inventory: {inventory:?}"
    );

    drop(guard);
    assert!(
        metadata::exists(&instance_lock::lock_path(data.path())),
        "dropping guard must release flock without unlinking .instance.lock"
    );
}

#[test]
fn process_lock_blocks_direct_contender_until_last_handle_drops() {
    let data = TempDir::new().expect("temp dir");
    let first = acquire_for_process(data.path()).expect("first process handle");
    let second = acquire_for_process(data.path()).expect("second in-process handle");

    let contender = acquire(data.path()).expect_err("direct contender must see AlreadyLocked");
    assert!(matches!(contender, InstanceLockError::AlreadyLocked { .. }));

    drop(first);
    let contender_while_second_lives =
        acquire(data.path()).expect_err("lock remains held until last process handle drops");
    assert!(matches!(
        contender_while_second_lives,
        InstanceLockError::AlreadyLocked { .. }
    ));

    drop(second);
    let reacquired = acquire(data.path()).expect("lock released when all handles drop");
    drop(reacquired);
}
