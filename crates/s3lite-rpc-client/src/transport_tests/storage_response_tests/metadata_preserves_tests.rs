use super::*;

#[tokio::test]
async fn verified_read_sends_the_checksum_and_returns_the_filled_range() {
    let grid = DisconnectedGrid::new();
    let (drive, request) = drive_reply(&grid, 200, b"abc".to_vec());
    let storage: &dyn StorageAPI = &drive;
    let mut bytes = [0; 3];
    let checksum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let mut verifier = BitrotVerifier {
        algorithm: SHA256,
        sum: hex::decode(checksum).unwrap(),
    };
    let size = storage
        .read_file(
            &Ctx::background(),
            StoragePath::new("catalog", "report.csv/part.1"),
            FileSlice {
                offset: 0,
                buf: &mut bytes,
            },
            Some(&mut verifier),
        )
        .await
        .unwrap();

    assert_eq!(size, 3);
    assert_eq!(&bytes, b"abc");
    let line = request.await.unwrap().first_line;
    assert!(line.starts_with("GET ") && line.contains("/rfile?"), "{line}");
    assert!(line.contains("balg=sha256"), "{line}");
    assert!(line.contains(&format!("bhash={checksum}")), "{line}");
}

#[tokio::test]
async fn read_xl_with_data_returns_the_opaque_extended_metadata() {
    let grid = DisconnectedGrid::new();
    let data = b"inline data".to_vec();
    let mut version = new_file_info("report.csv", 2, 2);
    version.data = Some(data.clone());
    version.size = data.len() as i64;
    version.mod_time = s3lite_time::Timestamp::now();
    let (_, raw) = XlMetaV2::encode_file_info(Default::default(), version).unwrap();
    let response = RawFileInfo { buf: Some(raw.clone()) };
    let (drive, request) = drive_reply(&grid, 200, response.marshal_msg(Vec::new()).unwrap());
    let storage: &dyn StorageAPI = &drive;
    let actual = storage
        .read_xl(&Ctx::background(), "catalog".into(), "report.csv".into(), true)
        .await
        .unwrap();
    assert_eq!(actual.buf, Some(raw));
    let line = request.await.unwrap().first_line;
    assert!(line.starts_with("GET ") && line.contains("/rxl?"), "{line}");
    assert!(line.contains("fp=report.csv") && line.contains("vol=catalog"), "{line}");
}

#[test]
fn raw_metadata_rpc_helper_preserves_the_messagepack_bin_wire_shape() {
    let metadata = RawFileInfo {
        buf: Some(b"XL2 ".to_vec()),
    };
    let encoded = msgp_marshal(&metadata).unwrap();
    let expected = b"\x81\xa1b\xc4\x04XL2 ";
    assert_eq!(encoded, expected);
    let decoded = msgp_decode_bytes::<RawFileInfo>(expected).unwrap();
    assert_eq!(decoded.buf, metadata.buf);
    assert!(msgp_decode_bytes::<RawFileInfo>(&expected[..expected.len() - 1]).is_err());
}

#[tokio::test]
async fn verify_file_preserves_the_reported_bitrot_result_for_each_part() {
    let grid = DisconnectedGrid::new();
    let results = vec![CHECK_PART_SUCCESS, CHECK_PART_FILE_CORRUPT];
    let response = CheckPartsResp {
        results: results.clone(),
    };
    let (drive, request) = drive_reply(&grid, 200, response.marshal_msg(vec![b' ', 0]).unwrap());
    let storage: &dyn StorageAPI = &drive;
    let version = FileInfo {
        name: "reports/q4.csv".into(),
        version_id: "93215c52-8b8f-4334-bacc-0dd6fc94a70d".into(),
        ..Default::default()
    };
    let outcome = storage
        .verify_file(
            &Ctx::background(),
            "catalog".into(),
            version.name.clone(),
            version.clone(),
        )
        .await
        .unwrap();
    assert_eq!(outcome.results, results);
    let request = request.await.unwrap();
    assert!(request.first_line.contains("/vfile?"), "{}", request.first_line);
    let mut sent = FileInfo::default();
    assert!(sent.unmarshal_msg(&request.body).unwrap().is_empty());
    assert_eq!(sent.name, version.name);
    assert_eq!(sent.version_id, version.version_id);
}

#[tokio::test]
async fn bulk_and_abandoned_cleanup_wait_for_the_drives_final_outcome() {
    let grid = DisconnectedGrid::new();
    let (drive, request) = drive_reply(&grid, 200, vec![b' ', b' ', 0]);
    let storage: &dyn StorageAPI = &drive;
    let paths = vec!["multipart/job/part.1".into(), "multipart/job/part.2".into()];
    storage
        .delete_bulk(&Ctx::background(), ".s3lite.sys".into(), paths.clone())
        .await
        .unwrap();
    let request = request.await.unwrap();
    assert!(request.first_line.contains("/dblk?"), "{}", request.first_line);
    let mut deleted = DeleteBulkReq::default();
    assert!(deleted.unmarshal_msg(&request.body).unwrap().is_empty());
    assert_eq!(deleted.paths, paths);

    let mut refused = vec![b' ', 1];
    refused.extend_from_slice(StorageError::VolumeNotFound.to_string().as_bytes());
    let (drive, request) = drive_reply(&grid, 200, refused);
    let storage: &dyn StorageAPI = &drive;
    let error = storage
        .clean_abandoned_data(&Ctx::background(), "retired".into(), "q4.csv".into())
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<StorageError>(),
        Some(&StorageError::VolumeNotFound)
    );
    let line = request.await.unwrap().first_line;
    assert!(line.contains("/cln?") && line.contains("vol=retired"), "{line}");
}

#[tokio::test]
async fn delete_versions_reports_request_failures_for_every_version() {
    let grid = DisconnectedGrid::new();
    let versions: Vec<_> = ["report-one", "report-two"]
        .into_iter()
        .map(|name| FileInfoVersions {
            name: name.into(),
            versions: vec![FileInfo {
                version_id: "f3c9f98c-a868-42cc-b78e-5cb8b5c7192c".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
        .collect();
    let refused = StorageError::VolumeNotFound.to_string();
    let (drive, request) = drive_reply(&grid, 503, refused.clone().into_bytes());
    let storage: &dyn StorageAPI = &drive;
    let result = storage
        .delete_versions(
            &Ctx::background(),
            "retired".into(),
            versions.clone(),
            DeleteOptions::default(),
        )
        .await;
    assert_eq!(result.len(), 2);
    assert!(result.into_iter().all(|error| error.unwrap().to_string() == refused));
    assert!(request.await.unwrap().first_line.contains("/dvers?"));

    let mut refusal_record = vec![b' ', 1];
    refusal_record.extend_from_slice(refused.as_bytes());
    let (drive, _) = drive_reply(&grid, 200, refusal_record);
    let result = drive
        .delete_versions(
            &Ctx::background(),
            "retired".into(),
            versions.clone(),
            DeleteOptions::default(),
        )
        .await;
    assert_eq!(result.len(), 2);
    assert!(result.into_iter().all(|error| error.unwrap().to_string() == refused));

    let (drive, _) = drive_reply(&grid, 200, vec![0]);
    let result = drive
        .delete_versions(
            &Ctx::background(),
            "retired".into(),
            versions.clone(),
            DeleteOptions::default(),
        )
        .await;
    assert_eq!(result.len(), 2);
    let errors: Vec<_> = result.into_iter().map(|error| error.unwrap().to_string()).collect();
    assert_eq!(errors[0], errors[1]);
    assert!(!errors[0].is_empty());

    let dialed = Arc::new(tokio::sync::Notify::new());
    let started = dialed.clone();
    let transport_failed = Arc::new(tokio::sync::Notify::new());
    let failure = transport_failed.clone();
    let mut transport = Transport::default();
    transport.dial_context = Some(Arc::new(move |_, _, _| {
        started.notify_one();
        let failure = failure.clone();
        Box::pin(async move {
            failure.notified().await;
            Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into())
        })
    }));
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let host = Arc::new(ScriptedHost(Arc::new(transport)));
    let drive = new_storage_rest_client(endpoint, false, &grid.manager, host).unwrap();
    let ended = Ctx::background().child();
    let delete = drive.delete_versions(&ended, "retired".into(), versions, DeleteOptions::default());
    let cancel = async {
        dialed.notified().await;
        ended.cancel();
        transport_failed.notify_one();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(delete, cancel) })
        .await
        .unwrap();
    assert_eq!(result.len(), 2);
    assert!(
        result
            .into_iter()
            .all(|error| error.unwrap().to_string() == "context canceled")
    );
    assert!(
        tokio::time::timeout(
            Duration::from_secs(5),
            drive.delete_versions(
                &Ctx::background(),
                "retired".into(),
                Vec::new(),
                DeleteOptions::default(),
            )
        )
        .await
        .unwrap()
        .is_empty()
    );
}
