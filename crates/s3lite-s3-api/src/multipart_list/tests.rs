//! The paging limits of ListParts, the sizes and ETags of the parts and the shaping of both listings.
use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::{Duration, SystemTime};

fn epoch(secs: u64) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

fn asked(marker: Option<i32>, max: Option<i32>) -> ListPartsInput {
    ListPartsInput { part_number_marker: marker, max_parts: max, ..Default::default() }
}

#[test]
fn a_negative_part_marker_and_a_negative_limit_are_answered_with_their_own_errors() {
    assert_eq!(parts_page(&asked(Some(-1), None)).unwrap_err().code(), from_code(ERR_INVALID_PART_NUMBER_MARKER).code());
    assert_eq!(parts_page(&asked(None, Some(-1))).unwrap_err().code(), from_code(ERR_INVALID_MAX_PARTS).code());
}

#[test]
fn an_unpaged_list_parts_request_pages_from_the_first_part_to_the_whole_page_limit() {
    let page = parts_page(&asked(None, None)).expect("a request without markers is a valid request");
    assert_eq!((page.part_number_marker, page.max_parts), (0, MAX_PARTS_LIST as i32));
}

#[test]
fn the_marker_and_the_limit_of_the_request_reach_the_object_layer_unchanged() {
    let page = parts_page(&asked(Some(7), Some(3))).expect("a paged request is a valid request");
    assert_eq!((page.part_number_marker, page.max_parts), (7, 3));
}

#[test]
fn the_parts_answer_names_the_upload_and_the_page_the_object_layer_returned() {
    let info = ListPartsInfo {
        bucket: "bucket".to_string(),
        object: "key".to_string(),
        upload_id: "upload-1".to_string(),
        part_number_marker: 3,
        next_part_number_marker: 5,
        max_parts: 2,
        is_truncated: true,
        ..Default::default()
    };
    let out = parts_output(&info);
    assert_eq!((out.bucket.as_deref(), out.key.as_deref(), out.upload_id.as_deref()), (Some("bucket"), Some("key"), Some("upload-1")));
    assert_eq!((out.part_number_marker, out.next_part_number_marker, out.max_parts, out.is_truncated), (Some(3), Some(5), Some(2), Some(true)));
    assert_eq!(out.storage_class.as_ref().map(|class| class.as_str()), Some(s3lite_services::cmd::GLOBAL_SRV_DEFAULT_STORAGE_CLASS), "the parts of an upload are listed under the storage class of the deployment");
    assert_eq!(out.owner.expect("the answer names an owner").id.as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
    assert_eq!(out.initiator.expect("the answer names an initiator").id.as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
    assert_eq!(out.parts.expect("an empty page is still a page").len(), 0);
    assert_eq!((out.checksum_algorithm.as_ref().map(|algorithm| algorithm.as_str()), out.checksum_type.as_ref().map(|kind| kind.as_str())), (None, None), "an upload with no checksum names none");
}

#[test]
fn the_checksum_algorithm_and_type_of_the_upload_are_shown_when_the_upload_carries_them() {
    let info = ListPartsInfo { checksum_algorithm: "CRC32C".to_string(), checksum_type: "composite".to_string(), ..Default::default() };
    let out = parts_output(&info);
    assert_eq!(out.checksum_algorithm.as_ref().map(|algorithm| algorithm.as_str()), Some("CRC32C"));
    assert_eq!(out.checksum_type.as_ref().map(|kind| kind.as_str()), Some("composite"));
}

#[test]
fn a_part_is_shown_with_the_quoted_etag_and_only_the_checksums_it_carries() {
    let part = PartInfo {
        part_number: 2,
        e_tag: "\"5b3c2a8-3\"".to_string(),
        size: 5_242_880,
        checksum_crc32: "AAAA".to_string(),
        checksum_sha256: "BBBB".to_string(),
        last_modified: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    };
    let shown = part_of(&part);
    assert_eq!(shown.part_number, Some(2));
    assert_eq!(shown.e_tag, Some(ETag::Strong("5b3c2a8-3".to_string())), "the quotes of the stored ETag are not part of its value");
    assert_eq!(shown.size, Some(5_242_880));
    assert_eq!(shown.last_modified, Some(epoch(1_700_000_000)));
    assert_eq!(shown.checksum_crc32.as_deref(), Some("AAAA"));
    assert_eq!(shown.checksum_sha256.as_deref(), Some("BBBB"));
    assert!(shown.checksum_crc32c.is_none() && shown.checksum_sha1.is_none() && shown.checksum_crc64nvme.is_none(), "an empty checksum is not answered as an empty string");
}

#[test]
fn the_uploads_answer_keeps_the_markers_of_the_page_and_shows_the_names_as_they_were_stored() {
    let info = ListMultipartsInfo {
        prefix: "a/".to_string(),
        key_marker: "a/b".to_string(),
        next_key_marker: "a/c".to_string(),
        upload_id_marker: "upload-1".to_string(),
        next_upload_id_marker: "upload-2".to_string(),
        max_uploads: 2,
        is_truncated: true,
        delimiter: "/".to_string(),
        common_prefixes: vec!["a/".to_string()],
        uploads: vec![MultipartInfo { upload_id: "upload-1".to_string(), object: "a/b".to_string(), initiated: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() }],
        ..Default::default()
    };
    let out = uploads_output("bucket", &info, "");
    assert_eq!(out.bucket.as_deref(), Some("bucket"));
    assert_eq!((out.prefix.as_deref(), out.key_marker.as_deref(), out.next_key_marker.as_deref()), (Some("a/"), Some("a/b"), Some("a/c")));
    assert_eq!((out.upload_id_marker.as_deref(), out.next_upload_id_marker.as_deref()), (Some("upload-1"), Some("upload-2")));
    assert_eq!((out.max_uploads, out.is_truncated), (Some(2), Some(true)));
    assert_eq!(out.delimiter.as_deref(), Some("/"));
    assert_eq!(out.encoding_type, None, "a listing that did not ask for an encoding names none");
    assert_eq!(
        out.common_prefixes.expect("the page has a common prefix").iter().filter_map(|group| group.prefix.clone()).collect::<Vec<String>>(),
        vec!["a/".to_string()]
    );
    let shown = out.uploads.as_ref().expect("the page has an upload");
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].key.as_deref(), shown[0].upload_id.as_deref()), (Some("a/b"), Some("upload-1")));
    assert_eq!(shown[0].initiated, Some(epoch(1_700_000_000)));
    assert_eq!(shown[0].owner.as_ref().expect("every upload has an owner").id.as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
}

#[test]
fn a_marker_the_object_layer_left_empty_is_not_answered_at_all() {
    let out = uploads_output("bucket", &ListMultipartsInfo::default(), "");
    assert_eq!(out.next_key_marker, None, "a truncated page names the next key marker, an untruncated one names nothing");
    assert_eq!(out.next_upload_id_marker, None);
    assert_eq!(out.delimiter, None, "a listing without a delimiter answers no delimiter");
    assert_eq!(out.common_prefixes, None, "no common prefixes is no element rather than an empty one");
    assert_eq!(out.uploads.expect("an empty page is still a page").len(), 0);
    assert_eq!((out.prefix.as_deref(), out.key_marker.as_deref(), out.upload_id_marker.as_deref()), (Some(""), Some(""), Some("")), "the markers of the request are always shown, even when empty");
}

#[test]
fn the_url_encoding_of_the_request_is_applied_to_every_name_the_answer_shows() {
    let info = ListMultipartsInfo {
        prefix: "a b/".to_string(),
        key_marker: "a b/c".to_string(),
        common_prefixes: vec!["a b/".to_string()],
        uploads: vec![MultipartInfo { object: "a b/c".to_string(), ..Default::default() }],
        ..Default::default()
    };
    let out = uploads_output("bucket", &info, "url");
    assert_eq!(out.encoding_type.as_ref().map(|encoding| encoding.as_str()), Some("url"));
    assert_eq!(out.prefix.as_deref(), Some("a+b/"));
    assert_eq!(out.key_marker.as_deref(), Some("a+b/c"));
    assert_eq!(out.common_prefixes.expect("the page has a common prefix")[0].prefix.as_deref(), Some("a+b/"));
    assert_eq!(out.uploads.expect("the page has an upload")[0].key.as_deref(), Some("a+b/c"));
}




use crate::doubles_tests::{ScriptedObjects, headers, request};
use s3lite_types::cmd::{ListMultipartsInfo, ListPartsInfo, MultipartInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_UPLOADS, ERR_INVALID_PART_NUMBER_MARKER};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::S3ErrorCode;
use std::sync::Arc;

fn parts(i: ListPartsInput, script: ScriptedObjects) -> (S3Result<ListPartsOutput>, Arc<ScriptedObjects>) {
    let (request, objects) = request("ListParts", ("bucket", "key"), http::Method::GET, "/key?uploadId=u-1", headers(&[]), i, script);
    (s3lite_rt::block_on(Adapter.list_parts(request)).map(|response| response.output), objects)
}

fn uploads(i: ListMultipartUploadsInput, script: ScriptedObjects) -> (S3Result<ListMultipartUploadsOutput>, Arc<ScriptedObjects>) {
    let (request, objects) = request("ListMultipartUploads", ("bucket", ""), http::Method::GET, "/bucket?uploads", headers(&[]), i, script);
    (s3lite_rt::block_on(Adapter.list_multipart_uploads(request)).map(|response| response.output), objects)
}

fn stored_parts() -> ListPartsInfo {
    ListPartsInfo {
        bucket: "bucket".to_string(),
        object: "key".to_string(),
        upload_id: "u-1".to_string(),
        part_number_marker: 1,
        next_part_number_marker: 3,
        max_parts: 2,
        is_truncated: true,
        parts: vec![
            PartInfo { part_number: 2, e_tag: "5b3c2a8".to_string(), size: 5_242_880, actual_size: 5_242_876, last_modified: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"), ..Default::default() },
            PartInfo { part_number: 3, e_tag: String::new(), size: 1_000, actual_size: 996, ..Default::default() },
        ],
        checksum_algorithm: "CRC32C".to_string(),
        checksum_type: "composite".to_string(),
        ..Default::default()
    }
}

#[test]
fn the_parts_of_an_upload_are_answered_with_the_page_the_layer_returned() {
    let script = ScriptedObjects { parts: stored_parts(), ..Default::default() };
    let (answer, layer) = parts(ListPartsInput { bucket: "bucket".to_string(), key: "key".to_string(), upload_id: "u-1".to_string(), part_number_marker: Some(1), max_parts: Some(2), ..Default::default() }, script);
    let out = answer.expect("a paged list parts request is valid");
    assert_eq!((out.bucket.as_deref(), out.key.as_deref(), out.upload_id.as_deref()), (Some("bucket"), Some("key"), Some("u-1")));
    assert_eq!((out.part_number_marker, out.next_part_number_marker, out.max_parts, out.is_truncated), (Some(1), Some(3), Some(2), Some(true)));
    assert_eq!(out.checksum_algorithm.as_ref().map(|algorithm| algorithm.as_str()), Some("CRC32C"));
    let shown = out.parts.expect("the page is there");
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].part_number, shown[0].size), (Some(2), Some(5_242_880)), "an unencrypted upload shows the size the layer stored");
    assert_eq!(shown[0].e_tag.as_ref().and_then(|tag| tag.as_strong()), Some("5b3c2a8"));
    assert_eq!(shown[1].e_tag, None, "a part with no etag has no etag field");
    assert_eq!(layer.asked(), vec!["list_object_parts u-1"], "the upload the request names is the upload the layer is asked about");
}

#[test]
fn a_compressed_upload_shows_the_size_of_the_data_the_client_sent() {
    let mut info = stored_parts();
    info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "on".to_string());
    let (answer, _) = parts(ListPartsInput { bucket: "bucket".to_string(), key: "key".to_string(), upload_id: "u-1".to_string(), ..Default::default() }, ScriptedObjects { parts: info, ..Default::default() });
    let out = answer.expect("a compressed upload is listed like any other");
    let shown = out.parts.expect("the page is there");
    assert_eq!((shown[0].size, shown[1].size), (Some(5_242_876), Some(996)), "the client sees the size of its own data, not the stored size");
}

#[test]
fn a_negative_part_marker_or_limit_is_refused_before_the_layer_is_asked() {
    let base = ListPartsInput { bucket: "bucket".to_string(), key: "key".to_string(), upload_id: "u-1".to_string(), ..Default::default() };
    let (answer, layer) = parts(ListPartsInput { part_number_marker: Some(-1), ..base.clone() }, ScriptedObjects::default());
    let error = answer.expect_err("there is no part zero minus one");
    assert_eq!(error.code(), from_code(ERR_INVALID_PART_NUMBER_MARKER).code());
    assert!(layer.asked().is_empty());

    let (answer, layer) = parts(ListPartsInput { max_parts: Some(-1), ..base }, ScriptedObjects::default());
    let error = answer.expect_err("a negative limit is no limit");
    assert_eq!(error.code(), from_code(ERR_INVALID_MAX_PARTS).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_failure_of_the_parts_listing_is_answered_as_an_s3_error() {
    let mut script = ScriptedObjects::default();
    script.listing_fail = Some("the drives are down".to_string());
    let (answer, layer) = parts(ListPartsInput { bucket: "bucket".to_string(), key: "key".to_string(), upload_id: "u-1".to_string(), ..Default::default() }, script);
    let error = answer.expect_err("the layer refused the page");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.request_id().as_deref(), Some("req-9"));
    assert_eq!(layer.asked(), vec!["list_object_parts u-1"], "the refusal happened after the layer was asked for the upload");
}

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
