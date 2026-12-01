use super::*;
use crate::admin_types::{DRIVE_STATE_FAULTY, DRIVE_STATE_OFFLINE, DRIVE_STATE_OK};

fn disk(info: std::result::Result<DiskInfo, StorageError>) -> Arc<drive::MetadataDrive> {
    Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound)).with_probe(info))
}

#[tokio::test]
async fn storage_reports_sort_by_capacity_and_mark_missing_and_faulty_drives() {
    const TEBIBYTE: u64 = 1024_u64.pow(4);
    let mut usage = DiskInfo {
        id: "reports-01".into(),
        mount_path: "/drives/reports-01".into(),
        total: 8 * TEBIBYTE,
        used: TEBIBYTE,
        free: 7 * TEBIBYTE,
        ..Default::default()
    };
    usage.metrics.api_calls.insert("ReadVersion".into(), 4);
    let healthy = disk(Ok(usage));
    let faulty = disk(Err(StorageError::FaultyDisk));
    let mut set = erasure_set(vec![Some(healthy.clone()), None, Some(faulty.clone())]);
    let endpoints = ["/drives/reports-01", "/drives/reports-02", "/drives/reports-03"]
        .map(|path| s3lite_types::cmd::new_endpoint(path).unwrap());
    set.get_endpoints = Arc::new(move || endpoints.to_vec());
    let ctx = Ctx::background();
    let full = set.storage_info(&ctx).await;
    assert_eq!(full.disks.iter().map(|disk| disk.state.as_str()).collect::<Vec<_>>(), [DRIVE_STATE_OFFLINE, DRIVE_STATE_FAULTY, DRIVE_STATE_OK]);
    let reports = &full.disks[2];
    assert_eq!((&*reports.uuid, reports.utilization), ("reports-01", 12.5));
    assert_eq!(reports.metrics.as_ref().unwrap().api_calls["ReadVersion"], 4);

    let local = set.local_storage_info(&ctx, false).await;
    assert_eq!(local.disks.len(), 3);
    assert_eq!(healthy.metrics_requests(), [true, false]);
    assert_eq!(faulty.metrics_requests(), [true, false]);
}

#[tokio::test]
async fn disk_selection_uses_idle_drives_before_scanning_and_healing_drives() {
    let healing_disk = disk(Ok(DiskInfo { id: "healing".into(), healing: true, ..Default::default() }));
    let scanning_disk = disk(Ok(DiskInfo { id: "scanning".into(), scanning: true, ..Default::default() }));
    let idle = disk(Ok(DiskInfo { id: "idle".into(), ..Default::default() }));
    let faulty = disk(Err(StorageError::FaultyDisk));
    let set = erasure_set(vec![Some(healing_disk), Some(scanning_disk), Some(idle), Some(faulty), None]);

    let (drives, infos, healing) = set.get_online_disks_with_healing_and_info(true).await;
    assert_eq!(healing, 1);
    assert_eq!(drives.len(), 3);
    assert_eq!(infos.iter().map(|info| info.id.as_str()).collect::<Vec<_>>(), ["idle", "scanning", "healing"]);

    let (drives, healing) = set.get_online_disks_with_healing(false).await;
    assert!(healing);
    assert_eq!(drives.len(), 2);
}

#[tokio::test]
async fn disk_reports_distinguish_format_access_root_and_deadline_failures() {
    use crate::admin_types::{
        DRIVE_STATE_CORRUPT, DRIVE_STATE_PERMISSION, DRIVE_STATE_ROOT_MOUNT, DRIVE_STATE_UNFORMATTED,
    };

    let cases = [
        (StorageError::CorruptedFormat, DRIVE_STATE_CORRUPT),
        (StorageError::CorruptedBackend, DRIVE_STATE_CORRUPT),
        (StorageError::DiskNotFound, DRIVE_STATE_OFFLINE),
        (StorageError::UnformattedDisk, DRIVE_STATE_UNFORMATTED),
        (StorageError::DiskAccessDenied, DRIVE_STATE_PERMISSION),
        (StorageError::DriveIsRoot, DRIVE_STATE_ROOT_MOUNT),
    ];
    let disks = cases
        .iter()
        .map(|(error, _)| Some(disk(Err(error.clone())) as Arc<dyn StorageAPI>))
        .collect();
    let mut set = erasure_set(disks);
    let count = cases.len();
    set.get_endpoints = Arc::new(move || {
        (0..count)
            .map(|index| s3lite_types::cmd::new_endpoint(&format!("/disks/{index}")).unwrap())
            .collect()
    });
    let report = set.storage_info(&Ctx::background()).await;
    let states: Vec<_> = report.disks.iter().map(|disk| disk.state.as_str()).collect();
    assert_eq!(states, cases.map(|(_, state)| state));

    let deadline = s3lite_ctx::CtxError::DeadlineExceeded.into();
    assert_eq!(disk_err_to_drive_state(Some(&deadline)), DRIVE_STATE_OFFLINE);
}

#[tokio::test]
async fn online_local_disk_selection_skips_drives_that_are_healing_or_unreachable() {
    let idle = disk(Ok(DiskInfo {
        id: "idle".into(),
        ..Default::default()
    }));
    let healing = disk(Ok(DiskInfo {
        id: "healing".into(),
        healing: true,
        ..Default::default()
    }));
    let unreachable = disk(Err(StorageError::DiskAccessDenied));
    let expected: Arc<dyn StorageAPI> = idle.clone();
    let set = erasure_set(vec![Some(idle), Some(healing), Some(unreachable), None]);
    let online = set.get_online_local_disks().await;
    assert_eq!(online.len(), 1);
    assert!(Arc::ptr_eq(&online[0], &expected));
}

#[tokio::test]
async fn set_shutdown_closes_each_available_drive() {
    let first = disk(Ok(DiskInfo::default()));
    let second = disk(Ok(DiskInfo::default()));
    let set = erasure_set(vec![Some(first.clone()), None, Some(second.clone()), None]);
    set.shutdown(&Ctx::background()).await.unwrap();
    assert_eq!(first.close_count(), 1);
    assert_eq!(second.close_count(), 1);
}
