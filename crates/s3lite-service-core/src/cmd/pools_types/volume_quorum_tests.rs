use super::*;

struct LivenessTransport(bool);

#[test]
fn trusted_replication_control_requests_can_be_distinguished_from_object_replicas() {
    let request = with_replication_trust(&Ctx::background(), true, false);
    assert!(is_trusted_replication(&request));
    assert!(!is_replica_trusted(&request));
}

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for LivenessTransport {
    async fn round_trip_streaming(
        &self,
        request: ::http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>,
    ) -> Result<::http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>> {
        use s3lite_kernel::domain::kernel::roundtrip::full_body;
        assert_eq!(request.method(), ::http::Method::GET);
        assert_eq!(request.uri().host(), Some("storage-west.example.test"));
        assert_eq!(request.uri().path(), "/s3lite/health/live");
        assert_eq!(xhttp::hdr::get(request.headers(), xhttp::SRV_PEER_CALL.get()), "true");
        if self.0 {
            return Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into());
        }
        Ok(::http::Response::new(full_body(Bytes::new())))
    }
}

#[tokio::test]
async fn publishing_peer_health_uses_the_internal_transport_and_reports_connection_failures() {
    let infra = InfraState::new();
    let endpoint = Endpoint {
        url: url::URL {
            scheme: "https".into(),
            host: "storage-west.example.test:9000".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    *infra.internode_transport.write() = Some(Arc::new(LivenessTransport(false)));
    is_server_resolvable(&infra, &endpoint, Duration::from_secs(1))
        .await
        .unwrap();

    *infra.internode_transport.write() = Some(Arc::new(LivenessTransport(true)));
    let error = is_server_resolvable(&infra, &endpoint, Duration::from_secs(1))
        .await
        .unwrap_err();
    let cause = error.downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(cause.kind(), std::io::ErrorKind::ConnectionRefused);
}

#[tokio::test]
async fn the_live_bucket_listing_keeps_buckets_seen_by_the_read_quorum() {
    let sys = SysDirs::standard();
    let disk = |volumes| {
        Arc::new(VolumeDisk {
            volumes,
            deleted: Err(StorageError::FileNotFound),
            info: None,
        }) as Arc<dyn StorageAPI>
    };
    let disks = [
        Some(disk(Ok(vec![volume("records"), volume("stray"), volume(sys.meta())]))),
        Some(disk(Ok(vec![volume("records"), volume("INVALID")]))),
        Some(disk(Err(StorageError::DiskNotFound))),
    ];
    let listed = dashmap::DashMap::new();
    list_all_buckets(&Ctx::background(), &disks, &listed, 2, &sys)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed.get("records").unwrap().count, 2);
    assert!(!listed.contains_key(sys.meta()));
    assert!(!listed.contains_key("stray"));

    let unavailable = [
        Some(disk(Err(StorageError::DiskNotFound))),
        Some(disk(Err(StorageError::DiskNotFound))),
    ];
    let result = list_all_buckets(&Ctx::background(), &unavailable, &dashmap::DashMap::new(), 2, &sys).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn failed_reads_of_deleted_bucket_metadata_are_reported_when_a_quorum_of_disks_fails() {
    let sys = SysDirs::standard();
    let failing = Arc::new(VolumeDisk {
        volumes: Ok(Vec::new()),
        deleted: Err(StorageError::FileCorrupt),
        info: None,
    }) as Arc<dyn StorageAPI>;
    let disks = [Some(failing.clone()), Some(failing)];
    let listed = dashmap::DashMap::new();
    let error = list_deleted_buckets(&Ctx::background(), &disks, &listed, 2, &sys).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt));
    assert!(listed.is_empty());
}

#[tokio::test]
async fn local_drive_reports_keep_positions_for_missing_and_unreadable_drives() {
    let disk = |info| {
        Arc::new(VolumeDisk {
            volumes: Ok(Vec::new()),
            deleted: Err(StorageError::FileNotFound),
            info: Some(info),
        }) as Arc<dyn StorageAPI>
    };
    let live = disk(Ok(DiskInfo {
        total: 10 << 30,
        free: 4 << 30,
        mount_path: "/export/drive-1".into(),
        ..Default::default()
    }));
    let unreachable = disk(Err(StorageError::DiskNotFound));
    let drives = [Some(live.clone()), None, Some(unreachable)];
    let reports = crate::cmd::get_disk_infos(&drives).await;
    assert_eq!(reports.len(), drives.len());
    let measured = reports[0].as_ref().unwrap();
    assert_eq!((measured.total, measured.free), (10 << 30, 4 << 30));
    assert!(reports[1].is_none() && reports[2].is_none());

    let registry = LocalDrives::new();
    let endpoint = Endpoint {
        url: url::URL {
            path: "/export/drive-1".into(),
            ..Default::default()
        },
        is_local: true,
        ..Default::default()
    };
    assert!(crate::cmd::get_storage_via_endpoint(&registry, &endpoint).is_none());
    registry.replace_map(HashMap::from([(endpoint.string(), live.clone())]));
    let registered = crate::cmd::get_storage_via_endpoint(&registry, &endpoint).unwrap();
    assert!(Arc::ptr_eq(&registered, &live));
}
