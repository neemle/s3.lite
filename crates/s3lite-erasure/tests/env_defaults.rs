//! `DefaultEngineHost`, the host of a library user: every value is the pre-start default of the Go static, and the hooks
//! that need a service report that none is installed. (Own test binary: the byte pool is process-wide.)
use s3lite_erasure::cmd::globalBytePoolCap;
use s3lite_erasure::env::{storageOpts, DefaultEngineHost, EngineHost};
use s3lite_types::cmd::NewEndpoint;
use std::time::Duration;

#[test]
fn the_drive_timeout_is_the_configured_default() {
    assert_eq!(
        DefaultEngineHost.drive_max_timeout(),
        s3lite_config::internal::config::drive::Config::default().GetMaxTimeout()
    );
    assert!(DefaultEngineHost.drive_max_timeout() > Duration::ZERO);
}

#[test]
fn no_storage_adapters_means_no_drives() {
    let ep = NewEndpoint("/tmp/s3lite-er-none").unwrap();
    let r = DefaultEngineHost.new_storage_api(ep, storageOpts::default());
    assert!(r.is_err(), "the engine cannot open a drive without the root's adapters");
}

#[test]
fn rename_all_defaults_to_the_filesystem_and_maps_a_missing_source() {
    let dir = std::env::temp_dir().join(format!("s3lite-er-ren-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a"), b"x").unwrap();
    let dst = dir.join("deep/er/b");
    DefaultEngineHost
        .rename_all(
            dir.join("a").to_str().unwrap(),
            dst.to_str().unwrap(),
            dir.to_str().unwrap(),
        )
        .unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), b"x", "destination parents are created");
    let err = DefaultEngineHost
        .rename_all(
            dir.join("gone").to_str().unwrap(),
            dir.join("c").to_str().unwrap(),
            dir.to_str().unwrap(),
        )
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&err, &s3lite_types::cmd::StorageError::FileNotFound),
        "{err:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_healing_tracker_store_is_not_installed() {
    let mut ht = s3lite_ports::cmd::healingTracker::default();
    let r = DefaultEngineHost
        .save_healing_tracker(&s3lite_ctx::Ctx::background(), &mut ht)
        .await;
    assert!(r.is_err());
}

#[test]
fn the_byte_pool_is_created_on_first_use() {
    assert!(globalBytePoolCap.IsNil(), "nothing stores a pool before the first use");
    let pool = globalBytePoolCap.Load();
    assert!(
        !globalBytePoolCap.IsNil(),
        "Load installs a default pool, it never meets a nil pool"
    );
    let b = pool.Get();
    assert!(b.capacity() > 0);
    pool.Put(b);
    // the same pool is handed out again
    assert!(std::sync::Arc::ptr_eq(&pool, &globalBytePoolCap.Load()));
}
