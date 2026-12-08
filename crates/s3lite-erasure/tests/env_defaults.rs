//! `DefaultEngineHost`, the host of a library user: every value is the pre-start default of the reference static, and
//! the hooks that need a service report that none is installed.
use s3lite_erasure::cmd::{default_byte_pool, new_erasure};
use s3lite_erasure::env::{StorageOpts, DefaultEngineHost, EngineHost};
use s3lite_types::cmd::new_endpoint;
use std::time::Duration;

#[test]
fn the_drive_timeout_is_the_configured_default() {
    assert_eq!(
        DefaultEngineHost.drive_max_timeout(),
        s3lite_config::internal::config::drive::Config::default().get_max_timeout()
    );
    assert!(DefaultEngineHost.drive_max_timeout() > Duration::ZERO);
}

#[test]
fn no_storage_adapters_means_no_drives() {
    let endpoint = new_endpoint("/tmp/s3lite-er-none").unwrap();
    let storage_api = DefaultEngineHost.new_storage_api(endpoint, StorageOpts::default());
    assert!(storage_api.is_err(), "the engine cannot open a drive without the root's adapters");
}

#[test]
fn rename_all_defaults_to_the_filesystem_and_maps_a_missing_source() {
    let directory = std::env::temp_dir().join(format!("s3lite-er-ren-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a"), b"x").unwrap();
    let destination = directory.join("deep/er/b");
    DefaultEngineHost
        .rename_all(
            directory.join("a").to_str().unwrap(),
            destination.to_str().unwrap(),
            directory.to_str().unwrap(),
        )
        .unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), b"x", "destination parents are created");
    let error = DefaultEngineHost
        .rename_all(
            directory.join("gone").to_str().unwrap(),
            directory.join("c").to_str().unwrap(),
            directory.to_str().unwrap(),
        )
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &s3lite_types::cmd::StorageError::FileNotFound),
        "{error:?}"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_healing_tracker_store_is_not_installed() {
    let mut ht = s3lite_ports::cmd::HealingTracker::default();
    let save_healing_tracker = DefaultEngineHost
        .save_healing_tracker(&s3lite_ctx::Ctx::background(), &mut ht)
        .await;
    assert!(save_healing_tracker.is_err());
}

#[test]
fn a_bare_coder_has_a_default_pool_of_its_own_and_with_pool_replaces_it() {
    let ctx = s3lite_ctx::Ctx::background();
    let first_coder = new_erasure(&ctx, 2, 2, 1 << 20).unwrap();
    let erasure = new_erasure(&ctx, 2, 2, 1 << 20).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first_coder.pool, &erasure.pool), "no process-wide pool: every bare coder has its own");
    let buffer = first_coder.pool.get_value();
    assert!(buffer.capacity() > 0);
    first_coder.pool.put(buffer);
    let shared = default_byte_pool();
    let first_coder = first_coder.with_pool(shared.clone());
    assert!(std::sync::Arc::ptr_eq(&first_coder.pool, &shared));
    assert!(std::sync::Arc::ptr_eq(&first_coder.pool, &shared), "a clone shares the pool");
}

#[test]
fn a_rename_that_fails_for_another_reason_keeps_the_os_error() {
    let directory = std::env::temp_dir().join(format!("s3lite-er-ren-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("occupied")).unwrap();
    std::fs::write(directory.join("occupied/inside"), b"y").unwrap();
    std::fs::write(directory.join("a"), b"x").unwrap();
    let error = DefaultEngineHost
        .rename_all(
            directory.join("a").to_str().unwrap(),
            directory.join("occupied").to_str().unwrap(),
            directory.to_str().unwrap(),
        )
        .unwrap_err();
    assert!(!s3lite_errkit::has(&error, &s3lite_types::cmd::StorageError::FileNotFound), "{error:?}");
    assert!(error.downcast_ref::<std::io::Error>().is_some(), "the operating system error is kept: {error:?}");
    assert_eq!(std::fs::read(directory.join("a")).unwrap(), b"x", "the source stays");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_default_system_directory_is_the_standard_one() {
    assert_eq!(DefaultEngineHost.sys_dirs().meta(), s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard().meta());
}
