//! The identities of the versions a purge of all versions decides by: the ids of the versions the drives show, the refusal that
//! carries them, and the revision of a version (what makes two writes of it the same write).
use super::super::*;
use super::*;
use crate::prelude::*;
use s3lite_stored_model::{Listed, MetadataError, ShardCounts, UnreadableVersion, Version, VersionEntry, VersionFlags, VersionId, VersionKind};

fn header(id: [u8; 16], flags: XlFlags) -> XlMetaV2VersionHeader {
    XlMetaV2VersionHeader { version_id: id, flags, ..Default::default() }
}

fn entry(id: [u8; 16], free_version: bool) -> VersionEntry {
    let listed = Listed { id: VersionId(id), modified_ns: 0, kind: VersionKind::Object };
    let version = Version::Unreadable(UnreadableVersion { id: listed.id, modified_ns: 0, kind: listed.kind, reason: MetadataError::Damaged, body: Vec::new() });
    VersionEntry { version, listed, fingerprint: [0; 4], flags: VersionFlags { free_version, ..Default::default() }, shards: ShardCounts::default(), writer_stamp: 0, carried: None }
}

#[test]
fn the_ids_of_the_versions_of_the_drives_are_listed_once_without_free_versions_and_the_null_version_has_its_name() {
    let first_drive = vec![entry([1; 16], false), entry([2; 16], true), entry([0; 16], false)];
    let second_drive = vec![entry([1; 16], false), entry([3; 16], false)];

    let ids = shallow_version_i_ds(&[first_drive, second_drive]);

    assert_eq!(ids, ["01010101-0101-0101-0101-010101010101", "null", "03030303-0303-0303-0303-030303030303"]);
    assert!(shallow_version_i_ds(&[]).is_empty());
}

#[test]
fn a_refusal_for_metadata_that_did_not_decode_reads_as_such_and_keeps_the_read_quorum_error_under_it() {
    let quorum = to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &["bucket", "object"]);
    let refusal = anyhow::Error::new(UndecodableHistory { ids: vec!["null".to_string()], err: quorum });

    assert!(format!("{refusal}").ends_with(": the metadata of a drive did not decode"), "{refusal}");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&refusal).is_some(), "the cause is reachable through the refusal");
    let found = s3lite_errkit::find::<_, UndecodableHistory>(&refusal).expect("the refusal is found by type");
    assert_eq!(found.ids, ["null"]);
}

fn encoded(version: &XlMetaV2Version) -> XlMetaV2ShallowVersion {
    let meta = version.marshal_msg(Vec::new()).ok().unwrap_or_default();
    XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { type_: version.type_, ..Default::default() }, meta }
}

fn legacy_version(change: impl Fn(&mut XlMetaV1Object)) -> XlMetaV2ShallowVersion {
    let mut legacy = XlMetaV1Object { version: "1.0.1".into(), format: "xl".into(), ..Default::default() };
    change(&mut legacy);
    encoded(&XlMetaV2Version { type_: LEGACY_TYPE, object_v1: Some(Box::new(legacy)), ..Default::default() })
}

#[test]
fn the_revision_of_a_legacy_version_ignores_what_differs_between_the_drives_of_one_write_and_follows_its_metadata() {
    let written = version_revision(&legacy_version(|_| {}), XL_META_VERSION);
    let on_another_drive = version_revision(&legacy_version(|legacy| {
        legacy.erasure.index = 3;
        legacy.erasure.checksums = vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![9, 9] }];
        legacy.srv.release = "another release".into();
    }), XL_META_VERSION);
    let with_metadata = version_revision(&legacy_version(|legacy| legacy.meta = Some(HashMap::from([("etag".to_string(), "e".to_string())]))), XL_META_VERSION);

    assert!(written == on_another_drive, "the index, the checksums of the shards and the release are not part of the revision");
    assert!(written != with_metadata, "the metadata of the object is");
    assert_eq!(written.header.signature, written.digest[..4], "the signature of a legacy version is a part of its digest");
}

#[test]
fn the_revision_of_an_object_ignores_the_erasure_index_and_that_of_a_marker_follows_its_system_metadata() {
    let object = |change: &dyn Fn(&mut XlMetaV2Object)| {
        let mut content = XlMetaV2Object::default();
        change(&mut content);
        version_revision(&encoded(&XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(content)), ..Default::default() }), XL_META_VERSION)
    };
    let written = object(&|_| {});
    assert!(written == object(&|content| content.erasure_index = 4), "the index of the drive is no part of the revision");
    assert!(written != object(&|content| content.size = 7), "the size is");

    let marker = |change: &dyn Fn(&mut XlMetaV2DeleteMarker)| {
        let mut content = XlMetaV2DeleteMarker::default();
        change(&mut content);
        version_revision(&encoded(&XlMetaV2Version { type_: DELETE_TYPE, delete_marker: Some(Box::new(content)), ..Default::default() }), XL_META_VERSION)
    };
    assert!(marker(&|_| {}) == marker(&|_| {}));
    assert!(marker(&|_| {}) != marker(&|content| content.mod_time = 5), "the time of the marker is");
}

#[test]
fn the_revision_of_metadata_that_does_not_decode_matches_the_same_bytes_only() {
    let garbage = |meta: &[u8]| XlMetaV2ShallowVersion { header: header([7; 16], XlFlags(0)), meta: meta.to_vec() };

    let first = version_revision(&garbage(&[0xC1, 1, 2, 3]), XL_META_VERSION);

    assert!(first == version_revision(&garbage(&[0xC1, 1, 2, 3]), XL_META_VERSION));
    assert!(first != version_revision(&garbage(&[0xC1, 1, 2, 4]), XL_META_VERSION));
    assert_eq!(first.header.version_id, [7; 16], "the header stays as stored");
}
