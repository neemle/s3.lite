use super::*;

pub(super) fn part(number: usize, size: i64, actual_size: i64, checksums: Option<HashMap<String, String>>) -> ObjectPartInfo {
    ObjectPartInfo {
        e_tag: format!("etag-{number}"),
        number,
        size,
        actual_size,
        checksums,
        ..Default::default()
    }
}

pub(super) fn stored(user_defined: &[(&str, &str)], parts: Vec<ObjectPartInfo>) -> ObjectInfo {
    let mut oi = ObjectInfo {
        parts,
        ..Default::default()
    };
    for (name, value) in user_defined {
        oi.user_defined.insert((*name).to_string(), (*value).to_string());
    }
    oi
}

const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";

pub(super) fn request(
    input: GetObjectAttributesInput,
    object: Option<ObjectInfo>,
    access: ScriptPolicy,
) -> (
    S3Request<GetObjectAttributesInput>,
    Arc<ScriptedObjects>,
    Arc<ScriptNotifier>,
) {
    let uri = match &input.version_id {
        Some(version) => format!("/records/archive?attributes&versionId={version}"),
        None => "/records/archive?attributes".to_string(),
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObjectAttributes",
        ("records", "archive"),
        Method::GET,
        &uri,
        headers(&[]),
        input,
        ScriptedObjects {
            object,
            ..Default::default()
        },
        access,
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

pub(super) fn attributes(names: &'static str) -> GetObjectAttributesInput {
    GetObjectAttributesInput {
        bucket: "records".into(),
        key: "archive".into(),
        object_attributes: vec![ObjectAttributes::from_static(names)],
        ..Default::default()
    }
}

#[tokio::test]
async fn an_attributes_request_requires_its_own_permission_before_reading_metadata() {
    let (request, objects, notifier) = request(
        attributes("ETag"),
        Some(ObjectInfo {
            e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
            ..Default::default()
        }),
        ScriptPolicy {
            only: Some(vec![policy::GET_OBJECT_ACTION]),
            ..Default::default()
        },
    );

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_honor_an_etag_match_before_announcing_the_read() {
    use crate::ctx::Prepared;

    let object = ObjectInfo {
        e_tag: "5d41402abc4b2a76b9719d911017c592".into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(attributes("ETag"), Some(object), ScriptPolicy::default());
    request.headers = headers(&[("if-match", "\"098f6bcd4621d373cade4e832627b4f6\"")]);
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).headers = request.headers.clone();

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::PreconditionFailed);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_return_the_selected_version_and_a_page_of_sparse_parts() {
    let input = GetObjectAttributesInput {
        max_parts: Some(1),
        part_number_marker: Some(1),
        version_id: Some(VERSION.into()),
        ..attributes("ETag, ObjectParts, ObjectSize, StorageClass, Checksum")
    };
    let object = ObjectInfo {
        version_id: VERSION.into(),
        e_tag: "5d41402abc4b2a76b9719d911017c592-3".into(),
        size: 30,
        storage_class: "STANDARD".into(),
        parts: vec![part(1, 10, 10, None), part(3, 11, 11, None), part(7, 9, 9, None)],
        ..Default::default()
    };
    let (request, objects, notifier) = request(input, Some(object), ScriptPolicy::default());

    let output = Adapter.get_object_attributes(request).await.unwrap().output;

    assert_eq!(output.version_id.as_deref(), Some(VERSION));
    assert_eq!(output.e_tag.unwrap().value(), "5d41402abc4b2a76b9719d911017c592-3");
    assert_eq!(output.storage_class.unwrap().as_str(), "STANDARD");
    assert_eq!(output.object_size, Some(30));
    assert!(output.checksum.is_none());
    let page = output.object_parts.unwrap();
    assert_eq!(page.is_truncated, Some(true));
    assert_eq!(page.part_number_marker, Some(1));
    assert_eq!(page.next_part_number_marker, Some(3));
    assert_eq!(page.total_parts_count, Some(3));
    let parts = page.parts.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].part_number, parts[0].size), (Some(3), Some(11)));
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_ATTRIBUTES)]
    );
}

#[tokio::test]
async fn invalid_attribute_names_and_part_paging_are_rejected_before_storage() {
    let invalid_limit = GetObjectAttributesInput {
        max_parts: Some(-1),
        ..attributes("ObjectParts")
    };
    let invalid_marker = GetObjectAttributesInput {
        part_number_marker: Some(-1),
        ..attributes("ObjectParts")
    };
    let no_attributes = GetObjectAttributesInput {
        object_attributes: Vec::new(),
        ..attributes("ETag")
    };
    for (input, code) in [
        (invalid_limit, ERR_INVALID_MAX_PARTS),
        (invalid_marker, ERR_INVALID_PART_NUMBER_MARKER),
        (no_attributes, ERR_INVALID_ATTRIBUTE_NAME),
        (attributes("ETag, ContentType"), ERR_INVALID_ATTRIBUTE_NAME),
    ] {
        let (request, objects, _) = request(input, None, ScriptPolicy::default());

        assert_eq!(
            get_object_attributes(request).await.unwrap_err().code(),
            from_code(code).code()
        );
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn attributes_reject_an_invalid_version_before_looking_up_the_object() {
    let input = GetObjectAttributesInput {
        version_id: Some("yesterday".into()),
        ..attributes("ETag")
    };
    let (request, objects, notifier) = request(input, None, ScriptPolicy::default());

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn attributes_require_the_customer_key_and_report_plaintext_part_sizes() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use crate::ctx::Prepared;
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};

    let customer_key = [27; 32];
    let config = AppState::new();
    let first_size = 5 << 20;
    let last_size = 45;
    let sealed_size = |size| ObjectInfo { size, ..Default::default() }.encrypted_size();
    let first_sealed = sealed_size(first_size);
    let last_sealed = sealed_size(last_size);
    let mut object = ObjectInfo {
        bucket: "records".into(), name: "archive".into(), size: first_sealed + last_sealed,
        parts: vec![part(1, first_sealed, 0, None), part(2, last_sealed, 0, None)],
        ..Default::default()
    };
    let key = new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &customer_key,
            bucket: "records", object: "archive", crypto_ctx: Default::default(),
        },
        &mut object.user_defined,
    ).await.unwrap();
    object.user_defined.insert(crypto::META_MULTIPART.into(), String::new());
    object.e_tag = hex::encode(key.seal_e_tag(&Md5::digest(b"private archive")));
    let (without_key, objects, notifier) = request(attributes("ObjectParts"), Some(object.clone()), ScriptPolicy::default());

    let error = Adapter.get_object_attributes(without_key).await.unwrap_err();

    let expected = from_code(s3lite_types::reloc::api_errors::ERR_SSE_ENCRYPTED_OBJECT);
    assert_eq!(error.code(), expected.code());
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());

    let request_headers = headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &STANDARD.encode(customer_key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &STANDARD.encode(Md5::digest(customer_key))),
    ]);
    for corrupt_part in [false, true] {
        let mut stored = object.clone();
        if corrupt_part {
            // The last part cannot describe a sealed stream if its stored size omits the authentication overhead.
            stored.parts[1].size = 1;
        }
        let (mut with_key, objects, notifier) = request(attributes("ObjectParts"), Some(stored), ScriptPolicy::default());
        with_key.headers = request_headers.clone();
        let prepared = with_key.extensions.get_mut::<Prepared>().unwrap();
        let head = Arc::make_mut(&mut prepared.head);
        head.secure = true;
        head.headers = request_headers.clone();

        let response = Adapter.get_object_attributes(with_key).await;

        assert_eq!(objects.asked(), ["get_object_info records archive"]);
        if corrupt_part {
            assert_eq!(response.unwrap_err().code().as_str(), "XS3liteObjectTampered");
            assert!(notifier.calls.lock().is_empty());
        } else {
            let parts = response.unwrap().output.object_parts.unwrap().parts.unwrap();
            assert_eq!(parts.iter().map(|part| part.size).collect::<Vec<_>>(), [Some(first_size), Some(last_size)]);
            assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_ATTRIBUTES)]);
        }
    }
}
