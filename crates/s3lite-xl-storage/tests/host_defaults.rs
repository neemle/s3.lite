//! The behaviour of the default host (library use): it must answer with the values the process-wide statics have before
//! the server starts.
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_admin_types as admin_types;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use std::sync::Arc;

#[test]
fn defaults_match_the_pre_start_statics() {
    let e = DefaultXlStorageHost::new();
    assert!(
        e.drive_max_timeout() > std::time::Duration::ZERO,
        "the default per-call drive timeout is positive"
    );
    assert_eq!(e.local_node_name(), "");
    assert!(!e.is_testing() && !e.is_cicd() && !e.is_erasure_sd() && !e.fs_osync());
    assert_eq!(e.root_disk_threshold(), 0);
    assert_eq!(
        e.inline_block(),
        128 * 1024,
        "objects up to 128 KiB are inlined by default"
    );
    assert!(!e.odirect_enabled());
    assert!(e.scanner_should_sleep(), "the scanner is throttled by default");
    assert!(
        e.drive_active_monitoring(),
        "active monitoring is on unless _S3LITE_DRIVE_ACTIVE_MONITORING says off"
    );
    let b = e.get_byte_buffer(1000);
    assert!(
        b.is_empty() && b.capacity() >= 1000,
        "a zero-length buffer with the asked capacity"
    );
}

#[test]
fn the_default_trace_bus_belongs_to_the_host_and_has_no_subscribers() {
    let h = DefaultXlStorageHost::new();
    let a = h.trace();
    let b = h.trace();
    assert!(Arc::ptr_eq(&a, &b), "one bus per host");
    assert!(!Arc::ptr_eq(&a, &DefaultXlStorageHost::new().trace()), "another host has its own bus");
    assert!(!Arc::ptr_eq(&a, &DefaultXlStorageHost::default().trace()), "a defaulted host has a bus of its own as well");
    assert_eq!(a.num_subscribers(admin_types::TRACE_STORAGE), 0);
    assert_eq!(a.num_subscribers(admin_types::TRACE_OS), 0);
}

#[test]
fn the_default_format_hook_reads_the_file_as_it_is_and_cleanup_does_nothing() {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-envdef-{}", std::process::id()));
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys/format.json"), b"{\"version\":\"1\"}").unwrap();
    let env = DefaultXlStorageHost::new();
    let (data, metadata) = env.format_migrate(directory.to_str().unwrap(), &SysDirs::new(".minio.sys").unwrap()).unwrap();
    assert_eq!(data, b"{\"version\":\"1\"}");
    assert_eq!(metadata.len(), data.len() as u64);

    env.cleanup_tmp(directory.to_str().unwrap(), &SysDirs::new(".minio.sys").unwrap());
    assert!(
        directory.join(".minio.sys/format.json").exists(),
        "the default cleanup touches nothing"
    );

    std::fs::remove_dir_all(&directory).unwrap();
    assert!(
        env.format_migrate(directory.to_str().unwrap(), &SysDirs::new(".minio.sys").unwrap()).is_err(),
        "a missing format file is an error, not an empty format"
    );
}
