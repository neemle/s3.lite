use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use s3lite_time::Timestamp;
use s3s::dto::EncodingType;
use std::time::{Duration, SystemTime};

fn epoch(secs: u64) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

#[test]
fn the_version_of_an_unversioned_write_shows_as_null() {
    let plain = ObjectInfo { version_id: String::new(), ..Default::default() };
    assert_eq!(version_id(&plain).as_deref(), Some(NULL_VERSION_ID));
    let versioned = ObjectInfo { version_id: "v-2".to_string(), ..Default::default() };
    assert_eq!(version_id(&versioned).as_deref(), Some("v-2"));
}

#[test]
fn a_delete_marker_is_shown_with_the_encoded_key_the_version_and_the_owner() {
    let view = View::of(Some(&"a/".to_string()), None, Some(&EncodingType::from("url".to_string())), Some(5));
    let object = ObjectInfo {
        name: "a/b c".to_string(),
        version_id: "v-9".to_string(),
        is_latest: true,
        mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    };
    let marker = marker_of(&view, &object);
    assert_eq!(marker.key.as_deref(), Some("a/b+c"), "the key is shown the way the listing encodes it");
    assert_eq!(marker.version_id.as_deref(), Some("v-9"));
    assert_eq!(marker.is_latest, Some(true));
    assert_eq!(marker.last_modified, Some(epoch(1_700_000_000)));
    assert_eq!(marker.owner.as_ref().and_then(|shown| shown.display_name.clone()).as_deref(), Some("s3lite"));
}

#[test]
fn a_delete_marker_of_an_unversioned_bucket_shows_the_null_version() {
    let view = View::of(None, None, None, None);
    let marker = marker_of(&view, &ObjectInfo { name: "gone".to_string(), ..Default::default() });
    assert_eq!(marker.version_id.as_deref(), Some(NULL_VERSION_ID));
    assert_eq!(marker.key.as_deref(), Some("gone"));
}

use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::errors::from_code;
use s3lite_services::cmd::{GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_STORAGE_CLASS, MAX_OBJECT_LIST};
use s3lite_types::cmd::{BucketInfo, ListObjectVersionsInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_KEYS, ERR_NOT_IMPLEMENTED};
use s3s::S3ErrorCode;
use std::sync::Arc;

fn input(prefix: Option<&str>, key_marker: Option<&str>, version_marker: Option<&str>, max_keys: Option<i32>) -> ListObjectVersionsInput {
    ListObjectVersionsInput {
        bucket: "bucket".to_string(),
        prefix: prefix.map(str::to_string),
        key_marker: key_marker.map(str::to_string),
        version_id_marker: version_marker.map(str::to_string),
        max_keys,
        ..Default::default()
    }
}

/// One page from the scripted layer: a current version, an older version, a delete marker and a nameless placeholder.
fn page() -> ListObjectVersionsInfo {
    let mod_time = Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range");
    ListObjectVersionsInfo {
        is_truncated: true,
        next_marker: "b/2".to_string(),
        next_version_id_marker: "v-7".to_string(),
        objects: vec![
            ObjectInfo { name: "a/1".to_string(), version_id: "v-2".to_string(), is_latest: true, size: 3, e_tag: "5b3c2a8".to_string(), mod_time, ..Default::default() },
            ObjectInfo { name: "a/1".to_string(), version_id: String::new(), size: 5, mod_time, ..Default::default() },
            ObjectInfo { name: "a/2".to_string(), version_id: "v-3".to_string(), delete_marker: true, mod_time, ..Default::default() },
            ObjectInfo { name: String::new(), ..Default::default() },
        ],
        prefixes: vec!["b/".to_string()],
        ..Default::default()
    }
}

fn listed(i: ListObjectVersionsInput, script: ScriptedObjects) -> (S3Result<ListObjectVersionsOutput>, Arc<ScriptedObjects>) {
    let (request, objects) = request("ListObjectVersions", ("bucket", ""), http::Method::GET, "/bucket?versions", headers(&[]), i, script);
    (s3lite_rt::block_on(Adapter.list_object_versions(request)).map(|response| response.output), objects)
}

fn scripted() -> ScriptedObjects {
    ScriptedObjects { bucket: Some(BucketInfo::default()), versions: page(), ..Default::default() }
}

#[test]
fn a_page_splits_versions_and_delete_markers_and_pages_by_both_markers() {
    let (answer, layer) = listed(input(None, Some("a/1"), Some("v-1"), None), scripted());
    let out = answer.expect("a version listing is a valid request");
    assert_eq!(out.name.as_deref(), Some("bucket"));
    assert_eq!((out.key_marker.as_deref(), out.version_id_marker.as_deref()), (Some("a/1"), Some("v-1")));
    assert_eq!((out.next_key_marker.as_deref(), out.next_version_id_marker.as_deref()), (Some("b/2"), Some("v-7")));
    assert_eq!(out.is_truncated, Some(true));
    assert_eq!(out.max_keys, Some(MAX_OBJECT_LIST as i32));
    let versions = out.versions.expect("a version listing always answers its versions");
    assert_eq!(versions.len(), 2, "the delete marker and the placeholder are not versions");
    assert_eq!(versions[0].version_id.as_deref(), Some("v-2"));
    assert_eq!(versions[0].is_latest, Some(true));
    assert_eq!(versions[0].e_tag.as_ref().and_then(|tag| tag.as_strong()), Some("5b3c2a8"));
    assert_eq!(versions[0].size, Some(3));
    assert_eq!(versions[0].storage_class.as_ref().map(|class| class.as_str()), Some(GLOBAL_SRV_DEFAULT_STORAGE_CLASS));
    assert_eq!(versions[0].owner.as_ref().and_then(|who| who.id.clone()).as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
    assert_eq!(versions[1].version_id.as_deref(), Some(NULL_VERSION_ID), "the version an unversioned write made shows as null");
    let markers = out.delete_markers.expect("a version listing always answers its markers");
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0].key.as_deref(), Some("a/2"));
    let prefixes = out.common_prefixes.expect("the prefixes are there");
    assert_eq!(prefixes.iter().map(|group| group.prefix.as_deref().unwrap_or_default()).collect::<Vec<_>>(), vec!["b/"]);
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_object_versions  a/1 v-1 1000"], "both markers and the limit reach the layer");
}

#[test]
fn a_page_with_no_next_version_marker_answers_an_empty_one() {
    let mut script = scripted();
    script.versions.next_version_id_marker = String::new();
    let (answer, _) = listed(input(None, None, None, None), script);
    let out = answer.expect("an unversioned bucket is listed the same way");
    assert_eq!(out.next_version_id_marker.as_deref(), Some(""), "the element is written also when there is no version to name");
    assert_eq!(out.key_marker.as_deref(), Some(""));
}

#[test]
fn a_key_marker_outside_the_prefix_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = listed(input(Some("a/"), Some("b/1"), None, None), scripted());
    let error = answer.expect_err("the listing cannot page out of the prefix");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
    assert!(layer.asked().is_empty(), "the request never reached the object layer");
}

#[test]
fn a_negative_limit_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = listed(input(None, None, None, Some(-1)), scripted());
    let error = answer.expect_err("a negative page limit is no limit");
    assert_eq!(error.code(), from_code(ERR_INVALID_MAX_KEYS).code());
    assert!(layer.asked().is_empty());
}

#[test]
fn a_failure_of_the_object_layer_is_answered_as_an_s3_error() {
    let mut script = scripted();
    script.listing_fail = Some("the drives are down".to_string());
    let (answer, layer) = listed(input(None, None, None, None), script);
    let error = answer.expect_err("the layer refused the listing");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.request_id().as_deref(), Some("req-9"));
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_object_versions    1000"], "the layer was asked with no prefix and both markers empty");
}

#[test]
fn the_versions_of_a_bucket_that_is_not_there_answer_no_such_bucket() {
    use s3lite_types::cmd::BucketNotFound;

    let missing = ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        versions: page(),
        ..Default::default()
    };
    let (answer, layer) = listed(input(None, None, None, None), missing);

    let error = answer.expect_err("a bucket that is not there has no versions");
    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(layer.asked(), ["get_bucket_info bucket"], "the versions of a bucket that is not there were never asked for");
}

use crate::reply::XmlDocument;
use s3s::xml::{Serialize, Serializer};

/// The document a client receives: the one the operation wrote itself, else the one s3s writes from the typed output; and
/// whether the operation wrote one.
fn wire_document(script: ScriptedObjects) -> (String, bool) {
    let (request, _) = request("ListObjectVersions", ("bucket", ""), http::Method::GET, "/bucket?versions", headers(&[]), input(None, None, None, None), script);
    let response = s3lite_rt::block_on(Adapter.list_object_versions(request)).expect("a version listing is a valid request");
    let written = response.extensions.get::<XmlDocument>().map(|XmlDocument(document)| document.clone());
    let own = written.is_some();
    let document = written.unwrap_or_else(|| {
        let mut document = Vec::new();
        let mut serializer = Serializer::new(&mut document);
        serializer.decl().and_then(|()| Serialize::serialize(&response.output, &mut serializer)).expect("written to memory");
        document
    });
    (String::from_utf8(document).expect("the document is UTF-8"), own)
}

/// What each element of the name holds.
fn entries<'a>(document: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    document.split(&open).skip(1).filter_map(|rest| rest.split(&close).next()).collect()
}

#[test]
fn every_delete_marker_entry_carries_an_empty_entity_tag_element() {
    let mut script = scripted();
    // a key that spells the markup of an entry is character data, not an entry
    let odd = "z<DeleteMarker></LastModified>".to_string();
    // only the markers have no tag in this listing
    script.versions.objects[1].e_tag = "0c1d9e4".to_string();
    script.versions.objects.push(ObjectInfo { name: odd, version_id: "v-4".to_string(), delete_marker: true, ..Default::default() });

    let (document, _) = wire_document(script);

    let markers = entries(&document, "DeleteMarker");
    assert_eq!(markers.len(), 2, "{document}");
    for marker in markers {
        assert_eq!(marker.matches("<ETag></ETag>").count(), 1, "{marker}");
        assert!(marker.contains("</LastModified><ETag></ETag>"), "{marker}");
    }
    let versions = entries(&document, "Version");
    assert_eq!(versions.len(), 2, "{document}");
    assert!(versions[0].contains("<ETag>\"5b3c2a8\"</ETag>"), "{document}");
    assert_eq!(document.matches("<ETag></ETag>").count(), 2, "only the delete markers hold an empty one: {document}");
}

#[test]
fn a_page_with_no_delete_marker_is_written_by_s3s() {
    let mut script = scripted();
    script.versions.objects.retain(|object| !object.delete_marker);
    script.versions.objects[1].e_tag = "0c1d9e4".to_string();

    let (document, own) = wire_document(script);

    assert!(!own, "there is nothing to add to the document");
    assert!(!document.contains("<ETag></ETag>"), "{document}");
}

#[test]
fn a_delete_marker_entry_carries_the_size_and_the_storage_class() {
    let (document, _) = wire_document(scripted());

    let markers = entries(&document, "DeleteMarker");
    assert_eq!(markers.len(), 1, "{document}");
    assert!(markers[0].contains("<Size>0</Size>"), "{document}");
    assert!(markers[0].contains(&format!("<StorageClass>{GLOBAL_SRV_DEFAULT_STORAGE_CLASS}</StorageClass>")), "{document}");
}

#[test]
fn versions_and_delete_markers_follow_each_other_in_the_order_of_the_listing() {
    let mut script = scripted();
    let after = ObjectInfo { name: "a/3".to_string(), version_id: "v-4".to_string(), e_tag: "77ae0f1".to_string(), ..Default::default() };
    script.versions.objects.push(after);

    let (document, _) = wire_document(script);

    assert_eq!(entries(&document, "VersionId"), ["v-2", NULL_VERSION_ID, "v-3", "v-4"], "{document}");
    let marker = document.find("<DeleteMarker>").expect("the marker is listed");
    assert!(document[marker..].contains("<Version>"), "a version follows the marker: {document}");
    // what surrounds the entries is kept
    for kept in ["<Name>bucket</Name>", "<CommonPrefixes><Prefix>b/</Prefix></CommonPrefixes>", "<NextVersionIdMarker>v-7</NextVersionIdMarker>"] {
        assert!(document.contains(kept), "{kept} in {document}");
    }
    assert!(document.ends_with("</Version></ListVersionsResult>"), "{document}");
}

#[test]
fn a_listing_with_delete_markers_writes_its_elements_in_the_order_of_the_original() {
    let mut script = scripted();
    script.versions.objects[1].e_tag = "0c1d9e4".to_string();
    let asked = ListObjectVersionsInput {
        delimiter: Some("/".to_string()),
        encoding_type: Some(EncodingType::from("url".to_string())),
        ..input(None, None, None, None)
    };
    let (request, _) = request("ListObjectVersions", ("bucket", ""), http::Method::GET, "/bucket?versions", headers(&[]), asked, script);
    let response = s3lite_rt::block_on(Adapter.list_object_versions(request)).expect("a version listing is a valid request");
    let XmlDocument(document) = response.extensions.get::<XmlDocument>().expect("a listing with a marker is its own document");
    let document = String::from_utf8(document.clone()).expect("the document is UTF-8");

    let opened: Vec<&str> = document
        .split('<')
        .filter(|tag| !tag.starts_with(['/', '?']))
        .filter_map(|tag| tag.split(['>', ' ']).next())
        .filter(|name| !name.is_empty())
        .collect();

    let around = ["ListVersionsResult", "Name", "Prefix", "KeyMarker", "NextKeyMarker", "NextVersionIdMarker", "VersionIdMarker", "MaxKeys", "Delimiter", "IsTruncated", "CommonPrefixes", "Prefix"];
    let entry = ["Key", "LastModified", "ETag", "Size", "Owner", "ID", "DisplayName", "StorageClass", "IsLatest", "VersionId"];
    let mut expected: Vec<&str> = around.to_vec();
    for name in ["Version", "Version", "DeleteMarker"] {
        expected.push(name);
        expected.extend(entry);
    }
    expected.push("EncodingType");
    assert_eq!(opened, expected, "{document}");
}

#[test]
fn a_version_with_no_entity_tag_carries_an_empty_element_and_an_ended_listing_an_empty_marker() {
    let mut script = scripted();
    script.versions.objects.retain(|object| !object.delete_marker);
    script.versions.next_version_id_marker = String::new();

    let (document, _) = wire_document(script);

    let versions = entries(&document, "Version");
    assert_eq!(versions.len(), 2, "{document}");
    assert!(versions[1].contains("<ETag></ETag>"), "{document}");
    assert!(document.contains("<NextVersionIdMarker></NextVersionIdMarker>"), "{document}");
}

#[test]
fn a_version_with_no_entity_tag_next_to_a_delete_marker_carries_an_empty_element() {
    let (document, _) = wire_document(scripted());

    let versions = entries(&document, "Version");
    assert_eq!(versions.len(), 2, "{document}");
    assert!(versions[1].contains("<ETag></ETag>"), "{document}");
}
