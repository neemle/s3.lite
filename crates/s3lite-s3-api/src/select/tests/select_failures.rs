use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn select_releases_the_lock_if_the_csv_cannot_be_opened_after_metadata_lookup() {
    let script = stored();
    *script.object_read_error.lock() = Some(s3lite_types::cmd::InsufficientReadQuorum::default().into());
    let (stack, objects, notifier) = fixture_with(script, ScriptPolicy::default());

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let error = String::from_utf8_lossy(&body);

    assert!(status.is_server_error(), "{error}");
    assert_eq!(
        objects.asked(),
        [
            "new_object_ns_lock records archive.csv",
            "get_object_info records archive.csv",
            "get_object_n_info records archive.csv",
        ]
    );
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn select_denies_an_object_whose_stored_tags_fail_the_read_policy() {
    use s3lite_services::cmd::new_policy_sys_over;

    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":"s3:GetObject","Resource":"arn:aws:s3:::records/*",
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"public"}}}]}"#.as_slice(),
        "records",
    ).unwrap();
    let mut script = stored();
    script.object.as_mut().unwrap().user_tags = "classification=internal".into();
    let (setup, objects, _, notifier) = request_with_notifier(
        "SelectObjectContent", ("records", "archive.csv"), Method::POST, URI, headers(&[]), (),
        script, ScriptPolicy::default(), ScriptMetadata { policy: Some(policy), ..Default::default() }, ScriptNotifier::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

    let response = stack::build(state, front::service(state)).oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));
    assert_eq!(objects.asked(), ["new_object_ns_lock records archive.csv", "get_object_info records archive.csv"]);
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn an_anonymous_select_gets_not_found_only_if_the_bucket_policy_allows_listing() {
    use s3lite_services::cmd::new_policy_sys_over;

    for allow_listing in [false, true] {
        let get = r#"{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],
            "Resource":["arn:aws:s3:::records/*"],
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"public"}}}"#;
        let list = if allow_listing {
            r#",{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:ListBucket"],
                "Resource":["arn:aws:s3:::records"]}"#
        } else {
            ""
        };
        let document = format!(r#"{{"Version":"2012-10-17","Statement":[{get}{list}]}}"#);
        let policy = policy::parse_bucket_policy_config(document.as_bytes(), "records").unwrap();
        let (setup, objects, _, notifier) = request_with_notifier(
            "SelectObjectContent",
            ("records", "archive.csv"),
            Method::POST,
            URI,
            headers(&[]),
            (),
            ScriptedObjects::default(),
            ScriptPolicy::default(),
            ScriptMetadata {
                policy: Some(policy),
                ..Default::default()
            },
            ScriptNotifier::default(),
        );
        let state = Prepared::of(&setup.extensions).state;
        state
            .buckets
            .policy_sys
            .svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));
        let stack = stack::build(state, front::service(state));

        let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();
        let (status, code) = if allow_listing {
            (StatusCode::NOT_FOUND, "NoSuchKey")
        } else {
            (StatusCode::FORBIDDEN, "AccessDenied")
        };

        assert_eq!(response.status(), status);
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{code}</Code>")));
        assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn select_does_not_open_the_object_when_the_namespace_lock_cannot_be_acquired() {
    let script = ScriptedObjects {
        locker: Arc::new(ScriptLocker {
            refuse: Some("namespace lock unavailable".into()),
            ..Default::default()
        }),
        ..stored()
    };
    let (stack, objects, notifier) = fixture_with(script, ScriptPolicy::default());

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock"]);
    assert_eq!(objects.asked(), ["new_object_ns_lock records archive.csv"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn select_requires_the_customer_key_before_opening_an_encrypted_csv() {
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::crypto;
    use s3lite_types::reloc::api_errors::ERR_SSE_ENCRYPTED_OBJECT;

    let config = Box::leak(Box::new(AppState::new()));
    let mut info = stored().object.unwrap();
    let object_key = new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &[47; 32],
            bucket: "records",
            object: "archive.csv",
            crypto_ctx: Default::default(),
        },
        &mut info.user_defined,
    )
    .await
    .unwrap();
    info.e_tag = hex::encode(object_key.seal_e_tag(&Md5::digest(CSV)));
    info.size = info.encrypted_size();
    let (stack, objects, notifier) = fixture_with(
        ScriptedObjects {
            object: Some(info),
            ..Default::default()
        },
        ScriptPolicy::default(),
    );

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let expected = crate::errors::from_code(ERR_SSE_ENCRYPTED_OBJECT);
    assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{}</Code>", expected.code().as_str())));
    assert_eq!(
        objects.asked(),
        [
            "new_object_ns_lock records archive.csv",
            "get_object_info records archive.csv"
        ]
    );
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn select_refuses_a_compressed_object_without_its_original_size() {
    use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

    let mut script = stored();
    script.object.as_mut().unwrap().user_defined.insert(
        format!("{RESERVED_METADATA_PREFIX}compression"),
        COMPRESSION_ALGORITHM_V2.into(),
    );
    let (stack, objects, notifier) = fixture_with(script, ScriptPolicy::default());

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("<Code>XS3liteInvalidDecompressedSize</Code>"), "{text}");
    assert_eq!(objects.asked(), ["new_object_ns_lock records archive.csv", "get_object_info records archive.csv"]);
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_select_response_releases_the_read_lock_and_the_object_reader() {
    use http_body_util::BodyExt as _;
    use std::time::Duration;

    let mut script = stored();
    let mut data = b"name,flag\n".to_vec();
    data.extend_from_slice(&b"archive,keep\n".repeat(128 * 1024));
    let mut info = script.object.take().unwrap();
    info.size = data.len() as i64;
    script.object = Some(info.clone());
    script.stored_object = Some(StoredObject { info, data });
    let (stack, objects, _) = fixture_with(script, ScriptPolicy::default());

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let first = tokio::time::timeout(Duration::from_secs(5), body.frame()).await.unwrap().unwrap().unwrap();
    assert!(first.data_ref().is_some_and(|bytes| !bytes.is_empty()));
    drop(body);

    tokio::time::timeout(Duration::from_secs(5), objects.read_closed.notified()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while objects.locker.calls.lock().last().is_none_or(|call| call != "r_unlock") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }).await.expect("the evaluator must release the namespace lock when the response is dropped");
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
}
