use super::*;

#[tokio::test]
async fn offline_remote_drive_keeps_its_topology_but_refuses_local_volume_changes() {
    let grid = DisconnectedGrid::new();
    let mut endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    endpoint.pool_idx = 3;
    endpoint.set_idx = 2;
    endpoint.disk_idx = 1;
    let (host, request) = in_memory_http_peer(200, Vec::new());
    let drive = new_storage_rest_client(endpoint.clone(), false, &grid.manager, host).unwrap();
    let storage: &dyn StorageAPI = &drive;
    assert_eq!(storage.get_disk_loc(), (3, 2, 1));
    assert_eq!(storage.string(), endpoint.string());
    assert_eq!(storage.hostname(), endpoint.host);
    assert_eq!(storage.endpoint().path, endpoint.path);
    assert!(!storage.is_local());
    assert!(storage.healing().is_none());
    let last = storage.last_conn();
    storage.close().unwrap();
    assert!(!storage.is_online());
    assert_eq!(storage.last_conn(), last);
    assert_eq!(
        storage.get_disk_id().unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );
    let ctx = Ctx::background();
    let closed = storage
        .read_file_stream(&ctx, StoragePath::new("catalog", "report.csv"), 0, 16)
        .await
        .err()
        .unwrap();
    assert_eq!(closed.downcast_ref::<StorageError>(), Some(&StorageError::DiskNotFound));
    let info = storage.disk_info(&ctx, Default::default()).await.unwrap_err();
    assert_eq!(info.downcast_ref::<StorageError>(), Some(&StorageError::DiskNotFound));
    let errors = [
        storage.make_vol(&ctx, "catalog".into()).await.unwrap_err(),
        storage
            .make_vol_bulk(&ctx, vec!["catalog".into(), "archive".into()])
            .await
            .unwrap_err(),
        storage.list_vols(&ctx).await.unwrap_err(),
        storage.delete_vol(&ctx, "retired".into(), false).await.unwrap_err(),
    ];
    for error in errors {
        assert_eq!(
            error.downcast_ref::<RequestError>(),
            Some(&RequestError::InvalidArgument)
        );
    }
    drop(drive);
    assert!(request.await.is_err());
}

#[tokio::test]
async fn disconnected_grid_calls_do_not_fall_back_to_http_for_directory_scans() {
    let grid = DisconnectedGrid::new();
    let (drive, request) = drive_reply(&grid, 200, Vec::new());
    let storage: &dyn StorageAPI = &drive;
    let ctx = Ctx::background();
    let listing = storage
        .list_dir(&ctx, "catalog".into(), StoragePath::new("catalog", "reports/"), 25)
        .await
        .unwrap_err();
    let parts = storage
        .check_parts(&ctx, "catalog".into(), "report.csv".into(), FileInfo::default())
        .await
        .unwrap_err();
    let scan = storage
        .ns_scanner(
            &ctx,
            Default::default(),
            NSScannerOpts {
                updates: None,
                scan_mode: Default::default(),
                should_sleep: Box::new(|| false),
            },
        )
        .await
        .unwrap_err();
    let volume = storage.stat_vol(&ctx, "catalog".into()).await.unwrap_err();
    let walk = storage
        .walk_dir(
            &ctx,
            WalkDirOptions {
                bucket: "catalog".into(),
                ..Default::default()
            },
            &mut tokio::io::sink(),
        )
        .await
        .unwrap_err();
    for error in [listing, parts, scan, volume, walk] {
        assert_eq!(error.downcast_ref::<StorageError>(), Some(&StorageError::DiskNotFound));
    }
    drop(drive);
    assert!(request.await.is_err());
}

#[tokio::test]
async fn closing_a_drive_refuses_metadata_and_bulk_operations_before_dialing() {
    let grid = DisconnectedGrid::new();
    let (drive, request) = drive_reply(&grid, 200, Vec::new());
    let storage: &dyn StorageAPI = &drive;
    storage.close().unwrap();
    let ctx = Ctx::background();
    let path = StoragePath::new("catalog", "report.csv");
    let version = VersionLoc {
        path: path.clone(),
        ..Default::default()
    };
    let mut range = [0; 2];
    let errors = [
        storage
            .create_file(
                &ctx,
                "catalog".into(),
                path.clone(),
                FileSource {
                    size: 2,
                    reader: &mut &b"ok"[..],
                },
            )
            .await
            .unwrap_err(),
        storage
            .read_version(
                &ctx,
                version,
                ReadOptions {
                    read_data: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err(),
        storage
            .read_xl(&ctx, "catalog".into(), "report.csv".into(), true)
            .await
            .unwrap_err(),
        storage
            .read_file(
                &ctx,
                path,
                FileSlice {
                    offset: 0,
                    buf: &mut range,
                },
                None,
            )
            .await
            .unwrap_err(),
        storage
            .read_parts(&ctx, ".s3lite.sys".into(), vec!["multipart/job/part.1.meta".into()])
            .await
            .unwrap_err(),
        storage
            .verify_file(&ctx, "catalog".into(), "report.csv".into(), FileInfo::default())
            .await
            .unwrap_err(),
        storage
            .delete_bulk(&ctx, ".s3lite.sys".into(), vec!["multipart/job/part.1".into()])
            .await
            .unwrap_err(),
        storage
            .stat_info_file(&ctx, "catalog".into(), "reports/*".into(), true)
            .await
            .unwrap_err(),
        storage
            .clean_abandoned_data(&ctx, "catalog".into(), "report.csv".into())
            .await
            .unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.downcast_ref::<StorageError>(), Some(&StorageError::DiskNotFound));
    }
    assert_eq!(range, [0, 0]);
    drop(drive);
    assert!(request.await.is_err());
}

#[tokio::test]
async fn the_remote_constructor_rejects_local_paths_and_an_unstarted_transport() {
    let grid = DisconnectedGrid::new();
    let host: Arc<dyn crate::RpcClientHost> = Arc::new(crate::DefaultRpcClientHost);
    let local = new_endpoint("/data/local-drive").unwrap();
    let bad_url = new_storage_rest_client(local, false, &grid.manager, host.clone())
        .err()
        .unwrap();
    assert!(bad_url.downcast_ref::<url::ParseError>().is_some());

    let remote = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let unavailable = new_storage_rest_client(remote, false, &grid.manager, host)
        .err()
        .unwrap();
    assert_eq!(unavailable.to_string(), "internode transport is not initialized");
}
