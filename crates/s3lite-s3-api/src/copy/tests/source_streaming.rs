use super::*;

pub(super) const DATA: &[u8] = b"archived record";
const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";

pub(super) fn fixture(source: &str, destination: &str) -> (stack::Stack, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (state, objects, notifier) = copy_state(source, destination, DATA);
    (stack::build(state, front::service(state)), objects, notifier)
}

pub(super) fn copy_state(
    source: &str,
    destination: &str,
    data: &[u8],
) -> (&'static AppState, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    copy_state_with_source(source, destination, data, |_| {})
}

pub(super) fn copy_state_with_source(
    source: &str,
    destination: &str,
    data: &[u8],
    configure: impl FnOnce(&mut ObjectInfo),
) -> (&'static AppState, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let same_key = source == destination;
    let checksum = if same_key {
        hash::new_checksum_from_data(hash::CHECKSUM_SHA256, data)
            .unwrap()
            .append_to(Vec::new(), None)
    } else {
        Vec::new()
    };
    let mut info = ObjectInfo {
        bucket: "records".into(),
        name: source.into(),
        size: data.len() as i64,
        e_tag: hex::encode(Md5::digest(data)),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        user_tags: "region=west".into(),
        user_defined: HashMap::from([("x-amz-meta-original".into(), "archive".into())]),
        checksum,
        ..Default::default()
    };
    configure(&mut info);
    let objects = ScriptedObjects {
        stored_object: Some(StoredObject {
            info: info.clone(),
            data: data.to_vec(),
        }),
        written: ObjectInfo {
            name: destination.into(),
            version_id: if same_key { String::new() } else { VERSION.into() },
            ..info
        },
        part: PartInfo {
            e_tag: hex::encode(Md5::digest(&data[2..7])),
            ..Default::default()
        },
        ..Default::default()
    };
    let (setup, objects, _, notifier) = request_with_notifier(
        "CopyObject",
        ("records", destination),
        Method::PUT,
        "/records/archive",
        headers(&[]),
        (),
        objects,
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: (!same_key).then(|| Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    (state, objects, notifier)
}

#[tokio::test]
async fn copying_between_keys_streams_the_source_bytes_and_preserves_metadata() {
    let (stack, objects, notifier) = fixture("source", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let (head, body) = stack.oneshot(request).await.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(
        head.status,
        StatusCode::OK,
        "{}; {:?}",
        String::from_utf8_lossy(&body),
        objects.asked()
    );
    assert_eq!(head.headers["x-amz-version-id"], VERSION);
    assert_eq!(
        objects.asked(),
        [
            "lock_objects 2",
            "get_object_n_info records source",
            "prepare_copy_object",
            "copy_object"
        ]
    );
    let writes = objects.copy_writes.lock();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].bytes, DATA);
    assert!(!writes[0].metadata_only);
    assert_eq!(writes[0].metadata["x-amz-meta-original"], "archive");
    assert_eq!(writes[0].metadata[xhttp::AMZ_OBJECT_TAGGING], "region=west");
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_COPY)]
    );
}

#[tokio::test]
async fn copying_a_legacy_source_name_with_a_literal_percent_reads_the_named_key() {
    let (service, objects, _) = fixture("report%", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/report%")
        .body(Body::empty())
        .unwrap();

    let response = service.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();

    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert!(objects.asked().iter().any(|call| call == "get_object_n_info records report%"));
    assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
}

#[tokio::test]
async fn copying_a_null_source_version_reports_its_identity_and_the_destination_expiration() {
    use s3lite_services::internal::bucket::lifecycle::Lifecycle;

    const XML: &[u8] = br#"<LifecycleConfiguration><Rule><ID>archive-retention</ID><Status>Enabled</Status>
        <Filter><Prefix>archive</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let (state, objects, _) = copy_state_with_source("source", "archive", DATA, |info| {
        info.version_id = "null".into();
        info.is_latest = true;
    });
    state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
        lifecycle: Some(Lifecycle::unmarshal_xml_bytes(XML).unwrap()),
        ..Default::default()
    })));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source?versionId=null")
        .body(Body::empty())
        .unwrap();

    let (head, body) = stack::build(state, front::service(state)).oneshot(request).await.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(head.headers["x-amz-copy-source-version-id"], "null");
    assert_eq!(head.headers["x-amz-version-id"], VERSION);
    let expiry = head.headers["x-amz-expiration"].to_str().unwrap();
    assert!(expiry.contains("rule-id=\"archive-retention\""), "{expiry}");
    assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
}

#[tokio::test]
async fn copying_reports_a_source_quorum_failure_after_checking_the_metadata() {
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;

    let (stack, objects, notifier) = fixture("source", "archive");
    *objects.open_after_info_error.lock() = Some(InsufficientReadQuorum {
        bucket: "records".into(), object: "source".into(), ..Default::default()
    }.into());
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let code = crate::errors::from_code(ERR_SLOW_DOWN_READ);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{}</Code>", code.code().as_str())));
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_failed_copy_plan_releases_the_reader_and_the_namespace_locks() {
    let (stack, objects, notifier) = fixture("source", "archive");
    *objects.copy_plan.lock() = Some(Err(anyhow::anyhow!("destination pool unavailable")));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        objects.asked(),
        [
            "lock_objects 2",
            "get_object_n_info records source",
            "prepare_copy_object"
        ]
    );
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    tokio::time::timeout(std::time::Duration::from_secs(1), objects.read_closed.notified())
        .await
        .expect("the read must close after the copy plan fails");
    assert!(objects.copy_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}
