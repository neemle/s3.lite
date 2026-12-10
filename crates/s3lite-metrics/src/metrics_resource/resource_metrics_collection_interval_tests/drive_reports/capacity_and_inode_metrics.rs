use super::*;

#[tokio::test]
async fn capacity_and_inode_metrics_include_only_drives_with_readable_info() {
    let app = AppState::new();
    let primary: Arc<dyn StorageAPI> = Arc::new(ResourceDrive(Some(DiskInfo {
        endpoint: "primary".into(),
        total: 4096,
        used: 1024,
        used_inodes: 32,
        free_inodes: 96,
        ..Default::default()
    })));
    let disconnected: Arc<dyn StorageAPI> = Arc::new(ResourceDrive(None));
    app.infra.drives.replace_map(HashMap::from([
        ("primary".into(), primary),
        ("disconnected".into(), disconnected),
    ]));

    collect_drive_metrics(&app, &RealtimeMetrics::default()).await;
    let labels = labelled("drive", "primary");
    for (name, value) in [
        (USED_BYTES, 1024.0),
        (TOTAL_BYTES, 4096.0),
        (USED_INODES, 32.0),
        (TOTAL_INODES, 128.0),
    ] {
        assert_eq!(metric_of(&app.tele, &DRIVE_SUBSYSTEM, &name, &labels).current, value);
    }
    let metrics = app.tele.resource_metrics_map.read();
    assert_eq!(metrics[&DRIVE_SUBSYSTEM].len(), 4);
}
