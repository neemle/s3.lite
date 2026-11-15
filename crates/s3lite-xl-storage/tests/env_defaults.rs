//! The pre-install behaviour of the environment (this binary never installs one): library use must work with the values
//! the process-wide statics have before the server starts.
use s3lite_ctx::Ctx;
use s3lite_madmin as madmin;
use s3lite_types::reloc::usage_cache::dataUsageCache;
use s3lite_xl_storage::env::env;
use std::sync::Arc;

#[test]
fn defaults_match_the_pre_start_statics() {
    let e = env();
    assert!(e.drive_max_timeout() > std::time::Duration::ZERO, "the default per-call drive timeout is positive");
    assert_eq!(e.local_node_name(), "");
    assert!(!e.is_testing() && !e.is_cicd() && !e.is_erasure_sd() && !e.fs_osync());
    assert_eq!(e.root_disk_threshold(), 0);
    assert_eq!(e.inline_block(), 128 * 1024, "objects up to 128 KiB are inlined by default");
    assert!(!e.odirect_enabled());
    assert!(e.scanner_should_sleep(), "the scanner is throttled by default");
    assert!(e.drive_active_monitoring(), "active monitoring is on unless _MINIO_DRIVE_ACTIVE_MONITORING says off");
    let b = e.get_byte_buffer(1000);
    assert!(b.is_empty() && b.capacity() >= 1000, "a zero-length buffer with the asked capacity");
}

#[test]
fn the_default_trace_bus_is_shared_and_has_no_subscribers() {
    let a = env().trace();
    let b = env().trace();
    assert!(Arc::ptr_eq(&a, &b), "one bus for the whole process");
    assert_eq!(a.NumSubscribers(madmin::TraceStorage), 0);
    assert_eq!(a.NumSubscribers(madmin::TraceOS), 0);
}

#[test]
fn the_default_format_hook_reads_the_file_as_it_is_and_cleanup_does_nothing() {
    let dir = std::env::temp_dir().join(format!("s3lite-xl-envdef-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".minio.sys")).unwrap();
    std::fs::write(dir.join(".minio.sys/format.json"), b"{\"version\":\"1\"}").unwrap();
    let (data, meta) = env().format_migrate(dir.to_str().unwrap()).unwrap();
    assert_eq!(data, b"{\"version\":\"1\"}");
    assert_eq!(meta.len(), data.len() as u64);

    env().cleanup_tmp(dir.to_str().unwrap());
    assert!(dir.join(".minio.sys/format.json").exists(), "the default cleanup touches nothing");

    std::fs::remove_dir_all(&dir).unwrap();
    assert!(env().format_migrate(dir.to_str().unwrap()).is_err(), "a missing format file is an error, not an empty format");
}

#[tokio::test]
async fn the_default_scanner_and_walker_report_not_installed_and_release_their_channels() {
    let dir = std::env::temp_dir().join(format!("s3lite-xl-envdef2-{}", std::process::id()));
    let ep = s3lite_types::cmd::NewEndpoint(dir.to_str().unwrap()).unwrap();
    // The root-disk guard of the default environment may refuse a directory on the root filesystem: a drive is only
    // needed as the argument, so a refusal ends this test early.
    let xl = match s3lite_xl_storage::cmd::newXLStorage(ep, false) {
        Ok(x) => x,
        Err(_) => return,
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let err = env()
        .ns_scanner(&xl, &Ctx::background(), s3lite_xl_storage::env::NsScanRequest {
            cache: dataUsageCache::default(),
            updates: Some(tx),
            scanMode: madmin::HealScanMode::default(),
            weSleep: Arc::new(|| false),
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err:#}");
    assert!(rx.recv().await.is_none(), "the updates channel is closed");
    let err = env()
        .walk_dir(&xl, &Ctx::background(), Default::default(), Box::new(tokio::io::sink()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err:#}");
    let _ = std::fs::remove_dir_all(&dir);
}
