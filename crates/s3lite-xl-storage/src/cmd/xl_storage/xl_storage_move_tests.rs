use super::super::format_xl::new_xl_storage_unset;
use crate::host::DefaultXlStorageHost;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::new_endpoint;
use std::sync::Arc;

#[test]
fn the_queued_trash_job_keeps_its_drive_dependencies_alive() {
    let storage = new_xl_storage_unset(
        &new_endpoint("/drive").unwrap(),
        Arc::new(DefaultXlStorageHost::new()),
        SysDirs::standard(),
        Ctx::background().child(),
    );
    let host = Arc::downgrade(&storage.host);
    let disk_info = Arc::downgrade(&storage.disk_info_cache);
    let purge_queue = storage.immediate_purge.downgrade();

    let job = storage.trash_job("/drive/bucket/expired", true, false);
    drop(storage);

    // The deadline worker can retain the job after the caller drops the drive.
    // Inspect the captured ownership without executing the now-detached job.
    let retained = (host.upgrade().is_some(), disk_info.upgrade().is_some(), purge_queue.upgrade().is_some());
    drop(job);
    assert_eq!(retained, (true, true, true));
    assert!(host.upgrade().is_none());
    assert!(disk_info.upgrade().is_none());
    assert!(purge_queue.upgrade().is_none());
}
