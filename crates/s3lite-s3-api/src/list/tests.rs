//! ListObjectsV2 driven through the handler: the continuation token is base64 on the wire and opaque inside, the
//! owner is shown only when `fetch-owner` asks for it, and the key count counts the common prefixes too.
use super::*;
use crate::reply::XmlDocument;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::errors::from_code;
use s3lite_services::cmd::{GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_STORAGE_CLASS, MAX_OBJECT_LIST};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketInfo, ObjectInfo};
use s3lite_types::reloc::api_errors::{ERR_INCORRECT_CONTINUATION_TOKEN, ERR_INVALID_MAX_KEYS, ERR_NOT_IMPLEMENTED};
use s3s::dto::EncodingType;
use s3s::{S3ErrorCode, S3Result};
use std::sync::Arc;

fn input(prefix: Option<&str>, delimiter: Option<&str>, token: Option<&str>, start_after: Option<&str>, fetch_owner: Option<bool>, max_keys: Option<i32>) -> ListObjectsV2Input {
    ListObjectsV2Input {
        bucket: "bucket".to_string(),
        prefix: prefix.map(str::to_string),
        delimiter: delimiter.map(str::to_string),
        continuation_token: token.map(str::to_string),
        start_after: start_after.map(str::to_string),
        fetch_owner,
        max_keys,
        ..Default::default()
    }
}

/// One page from the scripted layer: a stored key, a nameless placeholder and two common prefixes.
fn page() -> ListObjectsV2Info {
    ListObjectsV2Info {
        is_truncated: true,
        next_continuation_token: "b/2".to_string(),
        objects: vec![
            ObjectInfo {
                name: "a/1".to_string(),
                size: 3,
                e_tag: "5b3c2a8".to_string(),
                mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
                ..Default::default()
            },
            ObjectInfo { name: String::new(), ..Default::default() },
        ],
        prefixes: vec!["b/".to_string(), "c/".to_string()],
        ..Default::default()
    }
}

fn scripted() -> ScriptedObjects {
    ScriptedObjects { bucket: Some(BucketInfo::default()), listing_v2: page(), ..Default::default() }
}

/// The answer of the handler plus the layer it talked to, so a test can check both the document and the call.
fn list(i: ListObjectsV2Input, script: ScriptedObjects) -> (S3Result<ListObjectsV2Output>, Arc<ScriptedObjects>) {
    let (request, objects) = request("ListObjectsV2", ("bucket", ""), http::Method::GET, "/bucket?list-type=2", headers(&[]), i, script);
    (s3lite_rt::block_on(Adapter.list_objects_v2(request)).map(|response| response.output), objects)
}

#[test]
fn a_plain_page_shows_no_owner_and_counts_the_prefixes_in_the_key_count() {
    let (answer, _) = list(input(None, None, None, None, None, None), scripted());
    let out = answer.expect("a bare listing is a valid request");
    assert_eq!(out.name.as_deref(), Some("bucket"));
    assert_eq!(out.key_count, Some(3), "one key and two common prefixes are three names");
    assert_eq!(out.is_truncated, Some(true));
    assert_eq!(out.max_keys, Some(MAX_OBJECT_LIST as i32));
    assert_eq!(out.continuation_token, None, "a listing that was not paged echoes no token");
    assert_eq!(out.next_continuation_token.as_deref(), Some("Yi8y"), "the token of the next page is the layer's marker, base64 on the wire");
    let contents = out.contents.expect("a listing always answers its contents");
    assert_eq!(contents.len(), 1, "the nameless placeholder of the layer is not a key");
    assert_eq!(contents[0].owner, None, "without fetch-owner the client gets no owner");
    assert_eq!(contents[0].key.as_deref(), Some("a/1"));
    assert_eq!(contents[0].e_tag.as_ref().and_then(|tag| tag.as_strong()), Some("5b3c2a8"));
    assert_eq!(contents[0].storage_class.as_ref().map(|class| class.as_str()), Some(GLOBAL_SRV_DEFAULT_STORAGE_CLASS));
}

#[test]
fn fetch_owner_shows_the_owner_of_the_deployment_on_every_entry() {
    let (answer, _) = list(input(None, None, None, None, Some(true), None), scripted());
    let out = answer.expect("fetch-owner is a valid request");
    let contents = out.contents.expect("the page is there");
    assert_eq!(contents[0].owner.as_ref().and_then(|who| who.id.clone()).as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
}

#[test]
fn the_continuation_token_is_decoded_for_the_layer_and_echoed_back_encoded() {
    let (answer, layer) = list(input(Some("a/"), Some("/"), Some("YS8x"), Some("a/2"), Some(false), Some(5)), scripted());
    let out = answer.expect("a paged listing is a valid request");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_objects_v2 a/ a/1 5"], "the layer sees the decoded token, not the base64 the client sent");
    assert_eq!(out.continuation_token.as_deref(), Some("YS8x"), "the token of this page comes back unchanged");
    assert_eq!(out.start_after.as_deref(), Some("a/2"));
    assert_eq!(out.max_keys, Some(5));
}

#[test]
fn a_continuation_token_that_is_empty_or_not_base64_is_answered_as_the_token_error() {
    let (answer, layer) = list(input(None, None, Some(""), None, None, None), scripted());
    let error = answer.expect_err("a token must carry something");
    assert_eq!(error.code(), from_code(ERR_INCORRECT_CONTINUATION_TOKEN).code());
    assert!(layer.asked().is_empty(), "the request never reached the object layer");

    let (answer, layer) = list(input(None, None, Some("!!!not base64!!!"), None, None, None), scripted());
    let error = answer.expect_err("a token is base64 or nothing");
    assert_eq!(error.code(), from_code(ERR_INCORRECT_CONTINUATION_TOKEN).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_token_outside_the_prefix_is_refused_the_same_way_a_marker_would_be() {
    let (answer, layer) = list(input(Some("a/"), None, Some("Yi8y"), None, None, None), scripted());
    let error = answer.expect_err("the token pages inside the prefix only");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_negative_limit_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = list(input(None, None, None, None, None, Some(-1)), scripted());
    let error = answer.expect_err("a negative page limit is no limit");
    assert_eq!(error.code(), from_code(ERR_INVALID_MAX_KEYS).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_url_listing_encodes_the_names_and_reports_the_encoding_it_used() {
    let mut script = scripted();
    script.listing_v2.objects[0].name = "a b/1+2".to_string();
    script.listing_v2.prefixes = vec!["c d/".to_string()];
    let (answer, _) = list(ListObjectsV2Input { encoding_type: Some(EncodingType::from("url".to_string())), ..input(Some("a b/"), Some("/"), None, None, None, None) }, script);
    let out = answer.expect("an encoded listing is a valid request");
    assert_eq!(out.encoding_type.map(|kind| kind.as_str().to_string()), Some("url".to_string()));
    assert_eq!(out.contents.expect("the page is there")[0].key.as_deref(), Some("a+b/1%2B2"), "a plus in a key is escaped, so the encoding round-trips");
    assert_eq!(out.common_prefixes.expect("the prefixes are there")[0].prefix.as_deref(), Some("c+d/"));
    assert_eq!((out.prefix.as_deref(), out.delimiter.as_deref()), (Some("a+b/"), Some("/")));
    assert_eq!(out.key_count, Some(2));
}

#[test]
fn a_failure_of_the_object_layer_is_answered_as_an_s3_error_and_names_the_request() {
    let mut script = scripted();
    script.listing_fail = Some("the drives are down".to_string());
    let (answer, layer) = list(input(None, None, None, None, None, None), script);
    let error = answer.expect_err("the layer refused the listing");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.request_id().as_deref(), Some("req-9"));
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_objects_v2   1000"], "the layer was asked with no prefix, no token and the default limit");
}

fn kms_sealed_object() -> ObjectInfo {
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::{crypto, kms};

    let state = AppState::new();
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[25; 32]).unwrap()));
    let mut stored = ObjectInfo { bucket: "bucket".into(), name: "archive".into(), size: 7, ..Default::default() };
    let key = s3lite_rt::block_on(new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest { kind: Some(&crypto::S3), key_id: "", key: &[], bucket: "bucket", object: "archive", crypto_ctx: Default::default() },
        &mut stored.user_defined,
    )).unwrap();
    stored.e_tag = hex::encode(key.seal_e_tag(&Md5::digest(b"archive")));
    stored.size = stored.encrypted_size();
    stored
}

#[test]
fn a_listing_reports_an_unavailable_kms_when_an_etag_needs_unsealing() {
    let (result, objects) = list(
        input(None, None, None, None, None, None),
        ScriptedObjects { bucket: Some(BucketInfo::default()), listing_v2: ListObjectsV2Info { objects: vec![kms_sealed_object()], ..Default::default() }, ..Default::default() },
    );

    let error = result.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteEncryptionError");
    assert_eq!(objects.asked(), ["get_bucket_info bucket", "list_objects_v2   1000"]);
}

#[test]
fn legacy_and_version_listings_report_an_unavailable_kms() {
    use s3lite_types::cmd::{ListObjectVersionsInfo, ListObjectsInfo};
    use s3s::dto::{ListObjectVersionsInput, ListObjectsInput};

    let stored = kms_sealed_object();
    let (legacy, objects) = request(
        "ListObjects", ("bucket", ""), http::Method::GET, "/bucket", headers(&[]),
        ListObjectsInput { bucket: "bucket".into(), ..Default::default() },
        ScriptedObjects { bucket: Some(BucketInfo::default()), listing: ListObjectsInfo { objects: vec![stored.clone()], ..Default::default() }, ..Default::default() },
    );
    let (versions, versioned_objects) = request(
        "ListObjectVersions", ("bucket", ""), http::Method::GET, "/bucket?versions", headers(&[]),
        ListObjectVersionsInput { bucket: "bucket".into(), ..Default::default() },
        ScriptedObjects { bucket: Some(BucketInfo::default()), versions: ListObjectVersionsInfo { objects: vec![stored], ..Default::default() }, ..Default::default() },
    );

    let (legacy_error, versions_error) = s3lite_rt::block_on(async {
        (Adapter.list_objects(legacy).await.unwrap_err(), Adapter.list_object_versions(versions).await.unwrap_err())
    });

    assert_eq!(legacy_error.code().as_str(), "XS3liteEncryptionError");
    assert_eq!(versions_error.code().as_str(), "XS3liteEncryptionError");
    assert_eq!(objects.asked(), ["get_bucket_info bucket", "list_objects   1000"]);
    assert_eq!(versioned_objects.asked(), ["get_bucket_info bucket", "list_object_versions    1000"]);
}

#[test]
fn a_listing_of_a_bucket_that_is_not_there_answers_no_such_bucket() {
    use s3lite_types::cmd::BucketNotFound;

    let missing = ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        listing_v2: page(),
        ..Default::default()
    };
    let (answer, layer) = list(input(None, None, None, None, None, None), missing);

    let error = answer.expect_err("a bucket that is not there is not an empty page");
    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(layer.asked(), ["get_bucket_info bucket"], "the keys of a bucket that is not there were never asked for");
}

/// The document an answer carries in place of the one s3s writes, when it does.
fn own_document(script: ScriptedObjects) -> Option<String> {
    let (request, _) = request("ListObjectsV2", ("bucket", ""), http::Method::GET, "/bucket?list-type=2", headers(&[]), input(None, None, None, None, None, None), script);
    let response = s3lite_rt::block_on(Adapter.list_objects_v2(request)).expect("a bare listing is a valid request");
    response.extensions.get::<XmlDocument>().map(|XmlDocument(document)| String::from_utf8(document.clone()).expect("the document is UTF-8"))
}

#[test]
fn an_entry_with_no_entity_tag_carries_an_empty_element() {
    let mut script = scripted();
    script.listing_v2.objects[0].e_tag = String::new();

    let document = own_document(script).expect("s3s would leave the element out");

    assert!(document.contains("<ETag></ETag>"), "{document}");
    assert!(!document.contains("<ETag>\""), "an object with no tag has no quotes either: {document}");
}

#[test]
fn a_listing_whose_entries_all_have_a_tag_is_written_by_s3s() {
    assert_eq!(own_document(scripted()), None);
}
