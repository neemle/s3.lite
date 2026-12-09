use super::*;

fn stored_uploads() -> ListMultipartsInfo {
    ListMultipartsInfo {
        key_marker: "a".to_string(),
        upload_id_marker: "u-0".to_string(),
        next_key_marker: "b".to_string(),
        next_upload_id_marker: "u-2".to_string(),
        max_uploads: 1,
        is_truncated: true,
        uploads: vec![MultipartInfo { bucket: "bucket".to_string(), object: "a b/1".to_string(), upload_id: "u-1".to_string(), initiated: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() }],
        prefix: "a ".to_string(),
        delimiter: "/".to_string(),
        common_prefixes: vec!["a b/".to_string()],
        ..Default::default()
    }
}

#[test]
fn the_uploads_of_a_bucket_are_answered_with_their_markers_and_their_page() {
    let script = ScriptedObjects { uploads: stored_uploads(), ..Default::default() };
    let (answer, layer) = uploads(ListMultipartUploadsInput { bucket: "bucket".to_string(), prefix: Some("a ".to_string()), key_marker: Some("a".to_string()), upload_id_marker: Some("u-0".to_string()), delimiter: Some("/".to_string()), ..Default::default() }, script);
    let out = answer.expect("a listing of uploads is a valid request");
    assert_eq!(out.bucket.as_deref(), Some("bucket"));
    assert_eq!((out.key_marker.as_deref(), out.upload_id_marker.as_deref()), (Some("a"), Some("u-0")));
    assert_eq!((out.next_key_marker.as_deref(), out.next_upload_id_marker.as_deref()), (Some("b"), Some("u-2")));
    assert_eq!((out.max_uploads, out.is_truncated), (Some(1), Some(true)));
    assert_eq!(out.encoding_type, None, "a plain listing names no encoding");
    let shown = out.uploads.expect("a listing always answers its uploads");
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].upload_id.as_deref(), shown[0].key.as_deref()), (Some("u-1"), Some("a b/1")));
    assert_eq!(shown[0].initiator.as_ref().and_then(|who| who.id.clone()).as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
    let prefixes = out.common_prefixes.expect("the prefixes are there");
    assert_eq!(prefixes[0].prefix.as_deref(), Some("a b/"));
    assert_eq!(layer.asked(), vec!["list_multipart_uploads bucket"]);
}

#[test]
fn a_url_listing_of_uploads_encodes_every_name_and_reports_the_encoding() {
    let script = ScriptedObjects { uploads: stored_uploads(), ..Default::default() };
    let (answer, _) = uploads(ListMultipartUploadsInput { bucket: "bucket".to_string(), encoding_type: Some(EncodingType::from("url".to_string())), ..Default::default() }, script);
    let out = answer.expect("an encoded listing is a valid request");
    assert_eq!(out.encoding_type.map(|kind| kind.as_str().to_string()), Some("url".to_string()));
    assert_eq!(out.prefix.as_deref(), Some("a+"));
    assert_eq!(out.uploads.expect("the page is there")[0].key.as_deref(), Some("a+b/1"));
    assert_eq!(out.common_prefixes.expect("the prefixes are there")[0].prefix.as_deref(), Some("a+b/"));
}

#[test]
fn a_listing_of_uploads_without_common_prefixes_answers_no_such_field() {
    let mut info = stored_uploads();
    info.common_prefixes.clear();
    info.delimiter.clear();
    let (answer, _) = uploads(ListMultipartUploadsInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptedObjects { uploads: info, ..Default::default() });
    let out = answer.expect("a bucket with no grouped uploads is a valid request");
    assert_eq!(out.common_prefixes, None, "an empty group list is no field at all");
    assert_eq!(out.delimiter, None, "an empty delimiter is no field either");
}

#[test]
fn a_negative_upload_limit_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = uploads(ListMultipartUploadsInput { bucket: "bucket".to_string(), max_uploads: Some(-1), ..Default::default() }, ScriptedObjects::default());
    let error = answer.expect_err("a negative limit is no limit");
    assert_eq!(error.code(), from_code(ERR_INVALID_MAX_UPLOADS).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_failure_of_the_upload_listing_is_answered_as_an_s3_error() {
    let mut script = ScriptedObjects::default();
    script.listing_fail = Some("the drives are down".to_string());
    let (answer, _) = uploads(ListMultipartUploadsInput { bucket: "bucket".to_string(), ..Default::default() }, script);
    let error = answer.expect_err("the layer refused the listing");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn list_parts_reports_the_storage_class_recorded_at_upload_initiation() {
    let mut info = stored_parts();
    info.user_defined.insert(
        s3lite_services::internal::http::AMZ_STORAGE_CLASS.into(),
        "REDUCED_REDUNDANCY".into(),
    );
    let input = ListPartsInput {
        bucket: "bucket".into(),
        key: "key".into(),
        upload_id: "u-1".into(),
        ..Default::default()
    };
    let (response, objects) = parts(input, ScriptedObjects { parts: info, ..Default::default() });

    assert_eq!(response.unwrap().storage_class.unwrap().as_str(), "REDUCED_REDUNDANCY");
    assert_eq!(objects.asked(), ["list_object_parts u-1"]);
}

#[tokio::test]
async fn list_parts_reveals_sse_s3_sizes_and_etags_and_reports_a_missing_kms() {
    use crate::ctx::Prepared;
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::kms;

    let config = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("multipart-list", &[23; 32]).unwrap());
    *config.cells.cfg.kms.write() = Some(kms.clone());
    let payload = b"last part of an archive";
    let digest = Md5::digest(payload);
    let mut info = ListPartsInfo { bucket: "bucket".into(), object: "key".into(), upload_id: "u-1".into(), ..Default::default() };
    let key = new_encrypt_metadata_with(config.host_ports(), SealRequest {
        kind: Some(&crypto::S3), key_id: "", key: &[], bucket: "bucket", object: "key", crypto_ctx: Default::default(),
    }, &mut info.user_defined).await.unwrap();
    let plain_size = payload.len() as i64;
    info.parts.push(PartInfo {
        part_number: 2,
        e_tag: hex::encode(key.seal_e_tag(&digest)),
        actual_size: plain_size,
        size: s3lite_types::cmd::ObjectInfo { size: plain_size, ..Default::default() }.encrypted_size(),
        ..Default::default()
    });
    for kms_available in [true, false] {
        let (request, objects) = request(
            "ListParts", ("bucket", "key"), http::Method::GET, "/bucket/key?uploadId=u-1",
            headers(&[]), ListPartsInput { bucket: "bucket".into(), key: "key".into(), upload_id: "u-1".into(), ..Default::default() },
            ScriptedObjects { parts: info.clone(), ..Default::default() },
        );
        if kms_available {
            *Prepared::of(&request.extensions).state.cells.cfg.kms.write() = Some(kms.clone());
        }

        let result = Adapter.list_parts(request).await;

        if kms_available {
            let parts = result.unwrap().output.parts.unwrap();
            assert_eq!(parts[0].size, Some(plain_size));
            assert_eq!(parts[0].e_tag.as_ref().unwrap().value(), hex::encode(digest));
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.code(), from_code(s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED).code());
        }
        assert_eq!(objects.asked(), ["list_object_parts u-1"]);
    }
}

#[tokio::test]
async fn list_parts_of_an_sse_c_upload_reports_the_opaque_etag_and_plain_size() {
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};

    let state = AppState::new();
    let payload = b"archive footer";
    let mut info = ListPartsInfo { bucket: "bucket".into(), object: "key".into(), upload_id: "u-1".into(), ..Default::default() };
    let key = new_encrypt_metadata_with(state.host_ports(), SealRequest {
        kind: Some(&crypto::SSEC), key_id: "", key: &[42; 32], bucket: "bucket", object: "key", crypto_ctx: Default::default(),
    }, &mut info.user_defined).await.unwrap();
    let etag = hex::encode(key.seal_e_tag(&Md5::digest(payload)));
    let size = payload.len() as i64;
    info.parts.push(PartInfo {
        part_number: 1,
        e_tag: etag.clone(),
        actual_size: size,
        size: s3lite_types::cmd::ObjectInfo { size, ..Default::default() }.encrypted_size(),
        ..Default::default()
    });
    let (request, objects) = request(
        "ListParts", ("bucket", "key"), http::Method::GET, "/bucket/key?uploadId=u-1", headers(&[]),
        ListPartsInput { bucket: "bucket".into(), key: "key".into(), upload_id: "u-1".into(), ..Default::default() },
        ScriptedObjects { parts: info, ..Default::default() },
    );

    let parts = Adapter.list_parts(request).await.unwrap().output.parts.unwrap();

    assert_eq!(parts[0].size, Some(size));
    assert_eq!(parts[0].e_tag.as_ref().unwrap().value(), &etag[etag.len() - 32..]);
    assert_eq!(objects.asked(), ["list_object_parts u-1"]);
}
