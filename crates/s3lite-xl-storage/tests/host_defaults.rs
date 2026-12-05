//! The behaviour of the default host (library use): it must answer with the values the process-wide statics have before
//! the server starts.
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_admin_types as admin_types;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use std::sync::Arc;

#[test]
fn defaults_match_the_pre_start_statics() {
    let default_xl_storage_host = DefaultXlStorageHost::new();
    assert!(
        default_xl_storage_host.drive_max_timeout() > std::time::Duration::ZERO,
        "the default per-call drive timeout is positive"
    );
    assert_eq!(default_xl_storage_host.local_node_name(), "");
    assert!(!default_xl_storage_host.is_testing() && !default_xl_storage_host.is_cicd() && !default_xl_storage_host.is_erasure_sd() && !default_xl_storage_host.fs_osync());
    assert_eq!(default_xl_storage_host.root_disk_threshold(), 0);
    assert_eq!(
        default_xl_storage_host.inline_block(),
        128 * 1024,
        "objects up to 128 KiB are inlined by default"
    );
    assert!(!default_xl_storage_host.odirect_enabled());
    assert!(default_xl_storage_host.scanner_should_sleep(), "the scanner is throttled by default");
    assert!(
        default_xl_storage_host.drive_active_monitoring(),
        "active monitoring is on unless _S3LITE_DRIVE_ACTIVE_MONITORING says off"
    );
    let byte_buffer = default_xl_storage_host.get_byte_buffer(1000);
    assert!(
        byte_buffer.is_empty() && byte_buffer.capacity() >= 1000,
        "a zero-length buffer with the asked capacity"
    );
}

#[test]
fn the_default_trace_bus_belongs_to_the_host_and_has_no_subscribers() {
    let default_xl_storage_host = DefaultXlStorageHost::new();
    let trace = default_xl_storage_host.trace();
    let other_trace = default_xl_storage_host.trace();
    assert!(Arc::ptr_eq(&trace, &other_trace), "one bus per host");
    assert!(!Arc::ptr_eq(&trace, &DefaultXlStorageHost::new().trace()), "another host has its own bus");
    assert!(!Arc::ptr_eq(&trace, &DefaultXlStorageHost::default().trace()), "a defaulted host has a bus of its own as well");
    assert_eq!(trace.num_subscribers(admin_types::TRACE_STORAGE), 0);
    assert_eq!(trace.num_subscribers(admin_types::TRACE_OS), 0);
}

#[test]
fn the_default_format_hook_reads_the_file_as_it_is_and_cleanup_does_nothing() {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-envdef-{}", std::process::id()));
    std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
    std::fs::write(directory.join(".s3lite.sys/format.json"), b"{\"version\":\"1\"}").unwrap();
    let env = DefaultXlStorageHost::new();
    let (data, metadata) = env.format_migrate(directory.to_str().unwrap(), &SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    assert_eq!(data, b"{\"version\":\"1\"}");
    assert_eq!(metadata.len(), data.len() as u64);

    env.cleanup_tmp(directory.to_str().unwrap(), &SysDirs::new(".s3lite.sys").unwrap());
    assert!(
        directory.join(".s3lite.sys/format.json").exists(),
        "the default cleanup touches nothing"
    );

    std::fs::remove_dir_all(&directory).unwrap();
    assert!(
        env.format_migrate(directory.to_str().unwrap(), &SysDirs::new(".s3lite.sys").unwrap()).is_err(),
        "a missing format file is an error, not an empty format"
    );
}
