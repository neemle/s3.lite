use super::*;

#[tokio::test]
async fn stat_volume_uses_the_drive_subroute_and_returns_the_peers_volume() {
    let mut peer = GridPeer::connect().await;
    let endpoint = new_endpoint(&format!("{}{DRIVE}", peer.remote)).unwrap();
    let (host, http_request) = in_memory_http_peer(200, Vec::new());
    let drive = new_storage_rest_client(endpoint, false, &peer.manager, host).unwrap();
    let storage: &dyn StorageAPI = &drive;
    storage.set_disk_id("drive-b-id");

    let stat = storage.stat_vol(&peer.ctx, "catalog".into());
    let remote = async {
        let (route, request) = receive(&mut peer.wire).await;
        assert_eq!(request.op, grid::OP_REQUEST);
        assert_eq!(request.handler, grid::HANDLER_STAT_VOL);
        assert_eq!(route, Some(grid::make_sub_handler_id(grid::HANDLER_STAT_VOL, DRIVE)));
        let mut fields = grid::new_mss();
        fields.unmarshal_msg(request.payload.as_deref().unwrap()).unwrap();
        assert_eq!(fields.get_value("did"), "drive-b-id");
        assert_eq!(fields.get_value("vol"), "catalog");
        reply(
            &mut peer.wire,
            Message {
                op: grid::OP_RESPONSE,
                mux_id: request.mux_id,
                flags: grid::FLAG_EOF,
                payload: Some(
                    VolInfo {
                        name: "catalog".into(),
                        ..Default::default()
                    }
                    .marshal_msg(Vec::new())
                    .unwrap(),
                ),
                ..Default::default()
            },
        )
        .await;
    };
    let (result, ()) = tokio::time::timeout(WAIT, async { tokio::join!(stat, remote) })
        .await
        .unwrap();
    assert_eq!(result.unwrap().name, "catalog");
    assert!(storage.is_online());
    assert_eq!(storage.get_disk_id().unwrap(), "drive-b-id");
    drop(drive);
    assert!(http_request.await.is_err());
}

#[tokio::test]
async fn disk_info_reuses_cached_metrics_but_sends_no_op_probes_immediately() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let info = DiskInfo {
        total: 8192,
        free: 3072,
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.disk_info(&peer.ctx, DiskInfoOptions::default()),
        grid::HANDLER_DISK_INFO,
        Ok(info.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut options = DiskInfoOptions::default();
    assert!(options.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(options.disk_id, "drive-b-id");
    assert!(options.metrics);
    assert!(!options.no_op);
    assert_eq!(result.unwrap().free, 3072);

    let cached = tokio::time::timeout(WAIT, storage.disk_info(&peer.ctx, DiskInfoOptions::default()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cached.total, 8192);

    let refused = DiskInfo {
        error: StorageError::DiskStale.to_string(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.disk_info(
            &peer.ctx,
            DiskInfoOptions {
                no_op: true,
                ..Default::default()
            },
        ),
        grid::HANDLER_DISK_INFO,
        Ok(refused.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    assert!(options.unmarshal_msg(&request).unwrap().is_empty());
    assert!(options.no_op);
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );

    let options = DiskInfoOptions {
        no_op: true,
        ..Default::default()
    };
    let (result, _) = storage_request(
        &mut peer.wire,
        storage.disk_info(&peer.ctx, options),
        grid::HANDLER_DISK_INFO,
        Err(StorageError::DiskNotFound),
    )
    .await;
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );
}

#[tokio::test]
async fn rename_data_selects_the_inline_handler_only_when_the_version_carries_data() {
    let mut peer = GridPeer::connect().await;
    let drive = peer.drive();
    let storage: &dyn StorageAPI = &drive;
    let paths = RenameMove {
        src: StoragePath::new(".s3lite.sys", "tmp/commit"),
        dst: StoragePath::new("catalog", "reports/q4.csv"),
    };
    let version = FileInfo {
        name: "reports/q4.csv".into(),
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_data(&peer.ctx, paths.clone(), version.clone(), RenameOptions::default()),
        grid::HANDLER_RENAME_DATA2,
        Err(StorageError::DiskFull),
    )
    .await;
    let mut params = RenameDataHandlerParams::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    assert!(params.fi.data.is_none());
    assert_eq!(params.dst_path, "reports/q4.csv");
    assert_eq!(
        result.unwrap_err().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskFull)
    );

    let payload = b"quarter,sales".to_vec();
    let inline = FileInfo {
        data: Some(payload.clone()),
        ..version
    };
    let response = RenameDataResp {
        sign: vec![1, 2, 3, 4],
        ..Default::default()
    };
    let (result, request) = storage_request(
        &mut peer.wire,
        storage.rename_data(&peer.ctx, paths, inline, RenameOptions::default()),
        grid::HANDLER_RENAME_DATA_INLINE,
        Ok(response.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut params = RenameDataInlineHandlerParams::default();
    assert!(params.unmarshal_msg(&request).unwrap().is_empty());
    let info = params.rename_data_handler_params;
    assert_eq!(info.fi.data, Some(payload));
    assert_eq!(info.src_path, "tmp/commit");
    assert_eq!(result.unwrap().sign, response.sign);
}
