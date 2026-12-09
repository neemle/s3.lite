use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_restore_writes_to_the_path_returned_to_the_client() {
    let (request, objects) = select_request();
    let state = Prepared::of(&request.extensions).state;

    let response = Adapter.restore_object(request).await.unwrap();

    let path = response.output.restore_output_path.unwrap();
    let key = path.strip_prefix("results/").expect("the requested output bucket");
    assert!(key.starts_with("open-incidents/"));
    tokio::time::timeout(Duration::from_secs(2), async {
        while objects.put_writes.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("SELECT restore did not write the result at the advertised path");
    assert!(objects.asked().contains(&format!("put_object {key}")));
    let (bytes, metadata) = {
        let writes = objects.put_writes.lock();
        let [result] = writes.as_slice() else {
            panic!("expected one restored result")
        };
        (result.bytes.clone(), result.options.user_defined.clone())
    };
    assert!(
        metadata
            .iter()
            .any(|(name, value)| name.eq_ignore_ascii_case("x-amz-meta-report-source") && value == "archive")
    );
    assert_eq!(
        metadata[s3lite_services::internal::http::AMZ_STORAGE_CLASS],
        "REDUCED_REDUNDANCY"
    );
    assert_eq!(
        metadata[s3lite_services::internal::http::AMZ_OBJECT_TAGGING],
        "classification=report"
    );
    let key = decrypt_object_meta_with(state.host_ports(), &[], "results", key, &metadata)
        .await
        .unwrap();
    let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
        Cursor::new(bytes),
        sio::Config {
            key,
            ..Default::default()
        },
    )
    .unwrap();
    let mut result = Vec::new();
    reader.read_to_end(&mut result).unwrap();
    assert_eq!(result, b"incident\n");
}

#[tokio::test]
async fn restore_permissions_do_not_grant_write_access_to_the_output_bucket() {
    let (request, objects) = select_request();
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::RESTORE_OBJECT_ACTION]),
        ..Default::default()
    })));

    let error = restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(
        objects.asked(),
        ["get_object_info records archive.csv", "get_bucket_info results"]
    );
}

#[tokio::test]
async fn a_select_restore_rejects_invalid_output_object_names_and_metadata() {
    for invalid_prefix in [true, false] {
        let (mut request, objects) = select_request();
        let output = request
            .input
            .restore_request
            .as_mut()
            .unwrap()
            .output_location
            .as_mut()
            .unwrap()
            .s3
            .as_mut()
            .unwrap();
        let expected = if invalid_prefix {
            output.prefix = "../results".into();
            s3lite_types::reloc::api_errors::ERR_INVALID_OBJECT_NAME
        } else {
            output.user_metadata = Some(vec![MetadataEntry {
                name: Some("not an http field name".into()),
                value: Some("archive".into()),
            }]);
            s3lite_types::reloc::api_errors::ERR_INVALID_ARGUMENT
        };

        let error = Adapter.restore_object(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(expected).code());
        assert_eq!(
            objects.asked(),
            ["get_object_info records archive.csv", "get_bucket_info results"]
        );
        assert!(objects.put_writes.lock().is_empty());
    }
}

#[tokio::test]
async fn a_select_restore_rejects_an_overlong_encoded_output_path_or_an_invalid_storage_class_header() {
    for overlong_path in [true, false] {
        let (mut request, objects) = select_request();
        let output = request.input.restore_request.as_mut().unwrap().output_location.as_mut().unwrap().s3.as_mut().unwrap();
        if overlong_path {
            output.prefix = "📁".repeat(6000);
        } else {
            output.storage_class = Some(StorageClass::from_static("STANDARD\nREDUCED_REDUNDANCY"));
        }

        let error = Adapter.restore_object(request).await.unwrap_err();

        assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
        assert_eq!(objects.asked(), ["get_object_info records archive.csv", "get_bucket_info results"]);
        assert!(objects.put_writes.lock().is_empty());
    }
}
