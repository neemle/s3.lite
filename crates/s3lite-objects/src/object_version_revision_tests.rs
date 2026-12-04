use crate::internal::http as xhttp;
use crate::*;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(crate) fn object_info() -> FileInfo {
    let mut info = new_file_info("report.csv", 2, 2);
    info.volume = "reports".into();
    info.version_id = "11111111-1111-4111-8111-111111111111".into();
    info.data_dir = "22222222-2222-4222-8222-222222222222".into();
    info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.erasure.index = 1;
    info.size = 4;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 4,
        actual_size: 4,
        ..Default::default()
    }];
    info
}

fn encoded(info: FileInfo) -> XlMetaV2ShallowVersion {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    metadata.versions.into_iter().next().unwrap()
}

#[test]
fn a_version_revision_matches_its_shards_and_changes_with_user_metadata() {
    let mut first = object_info();
    first.metadata.insert("content-type".into(), "text/csv".into());
    first
        .metadata
        .insert("x-amz-meta-report-date".into(), "2026-11-28".into());
    let mut second = first.clone();
    second.erasure.index = 2;
    let first = version_revision(&encoded(first), XL_META_VERSION);
    assert!(first == version_revision(&encoded(second.clone()), XL_META_VERSION));

    second
        .metadata
        .insert("x-amz-meta-report-date".into(), "2026-11-29".into());
    assert_ne!(first.digest, version_revision(&encoded(second), XL_META_VERSION).digest);
}

#[test]
fn the_restore_neutral_revision_ignores_restore_progress_and_preserves_other_metadata() {
    let mut ongoing = object_info();
    ongoing
        .metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let mut untouched = object_info();
    let with_restore = encoded(ongoing);
    let without_restore = encoded(untouched.clone());
    assert_ne!(
        version_revision(&with_restore, XL_META_VERSION).digest,
        version_revision(&without_restore, XL_META_VERSION).digest,
    );
    let neutral = restore_neutral_revision(&with_restore, XL_META_VERSION).unwrap();
    assert!(neutral == restore_neutral_revision(&without_restore, XL_META_VERSION).unwrap());

    untouched.metadata.insert("content-type".into(), "text/csv".into());
    let changed = restore_neutral_revision(&encoded(untouched), XL_META_VERSION).unwrap();
    assert_ne!(neutral.digest, changed.digest);
}

#[test]
fn delete_markers_and_truncated_metadata_do_not_produce_a_restore_generation() {
    let mut deleted = object_info();
    deleted.deleted = true;
    let marker = encoded(deleted);
    assert!(restore_neutral_revision(&marker, XL_META_VERSION).is_none());
    assert_eq!(marker.header.type_, DELETE_TYPE);
    assert_eq!(version_revision(&marker, XL_META_VERSION).header.type_, DELETE_TYPE);

    let mut damaged = encoded(object_info());
    damaged.meta.truncate(1);
    assert!(restore_neutral_revision(&damaged, XL_META_VERSION).is_none());
    let revision = version_revision(&damaged, XL_META_VERSION);
    assert!(revision.header == damaged.header);
    assert!(revision == version_revision(&damaged.clone(), XL_META_VERSION));
    damaged.meta.clear();
    assert_ne!(revision.digest, version_revision(&damaged, XL_META_VERSION).digest);
}

#[test]
fn healing_copies_only_restore_fields_that_have_a_quorum_for_the_same_version() {
    let mut latest = object_info();
    latest.metadata.insert("content-type".into(), "text/csv".into());
    let mut restoring = latest.clone();
    restoring
        .metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let mut other_revision = restoring.clone();
    other_revision.mod_time = Timestamp::from_secs_nanos(1_700_000_001, 0);

    let (healed, error) = restore_heal_meta(&[restoring.clone(), latest.clone(), other_revision], latest.clone(), 2);
    assert!(
        error
            .as_ref()
            .is_some_and(|error| s3lite_errkit::has(error, &ErasureError::ReadQuorum))
    );
    assert_eq!(healed.metadata, latest.metadata);

    let (healed, error) = restore_heal_meta(&[restoring.clone(), latest.clone(), restoring], latest, 2);
    assert!(error.is_none());
    assert_eq!(healed.metadata[xhttp::AMZ_RESTORE], "ongoing-request=\"true\"");
    assert_eq!(healed.metadata["content-type"], "text/csv");
}

#[test]
fn a_legacy_revision_matches_different_shard_hashes_and_release_versions() {
    use s3lite_types::reloc::erasure::SHA256;
    use sha2::{Digest, Sha256};

    let object = object_info();
    let mut metadata = XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo {
            size: object.size,
            mod_time: object.mod_time,
            ..Default::default()
        },
        erasure: object.erasure,
        parts: object.parts,
        data_dir: "legacy".into(),
        meta: Some(HashMap::from([("content-type".into(), "text/csv".into())])),
        ..Default::default()
    };
    metadata.srv.release = "RELEASE.2021-12-10T23-03-39Z".into();
    metadata.erasure.checksums = vec![ChecksumInfo {
        part_number: 1,
        algorithm: SHA256,
        hash: Sha256::digest(b"re").to_vec(),
    }];
    let encode = |legacy| {
        let mut metadata = XlMetaV2::default();
        metadata.add_legacy(legacy).unwrap();
        version_revision(&metadata.versions[0], XL_META_VERSION)
    };
    let first = encode(metadata.clone());
    metadata.erasure.index = 2;
    metadata.srv.release = "RELEASE.2022-01-25T19-56-04Z".into();
    metadata.erasure.checksums[0].hash = Sha256::digest(b"ad").to_vec();
    let second = encode(metadata.clone());
    assert_eq!(first.header.type_, LEGACY_TYPE);
    assert!(first == second);
    assert_eq!(
        first.header.signature.as_slice(),
        &first.digest[..first.header.signature.len()]
    );
    metadata
        .meta
        .as_mut()
        .unwrap()
        .insert("content-type".into(), "application/csv".into());
    assert_ne!(first.digest, encode(metadata).digest);
}

#[test]
fn a_revision_counts_the_etag_of_a_part_and_the_original_size_it_records() {
    let plain = encoded(object_info());

    let mut with_etag = object_info();
    with_etag.parts[0].e_tag = "9a1f8cba4a4c8d5b".into();
    assert_ne!(
        version_revision(&encoded(with_etag), XL_META_VERSION).digest,
        version_revision(&plain, XL_META_VERSION).digest,
        "the ETag of a part belongs to the revision of the version",
    );

    let mut without_original_size = object_info();
    without_original_size.parts[0].actual_size = 0;
    assert_ne!(
        version_revision(&encoded(without_original_size), XL_META_VERSION).digest,
        version_revision(&plain, XL_META_VERSION).digest,
        "a version that recorded no original size is not the version that did",
    );
}

#[test]
fn metadata_that_cannot_be_decoded_leaves_the_version_without_a_read_quorum() {
    use s3lite_ctx::Ctx;

    let set = crate::restore_generation_tests::erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let quorum = VersionQuorum {
        erasure: &set,
        ctx: &ctx,
        object: ObjectRef::new("reports", "report.csv"),
        drive_count: 4,
    };

    let mut damaged = encoded(object_info());
    damaged.meta.truncate(1);
    assert_eq!(quorum.read_quorum(&damaged, XL_META_VERSION), 5, "undecodable metadata: every drive has to be read");

    let mut empty = encoded(object_info());
    empty.meta.clear();
    assert_eq!(quorum.read_quorum(&empty, XL_META_VERSION), 5);
}

#[test]
fn a_drive_that_answered_nothing_or_a_delete_marker_contributes_no_restore_fields() {
    let mut latest = object_info();
    latest.metadata.insert("content-type".into(), "text/csv".into());
    let mut restoring = latest.clone();
    restoring
        .metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let mut marker = latest.clone();
    marker.deleted = true;
    let mut other_time = latest.clone();
    other_time.mod_time = Timestamp::from_secs_nanos(1_700_000_001, 0);

    let (healed, error) = restore_heal_meta(&[FileInfo::default(), marker, other_time, restoring.clone(), restoring], latest.clone(), 2);

    assert!(error.is_none(), "a drive that answered nothing is not counted against the quorum: {error:?}");
    assert_eq!(healed.metadata[xhttp::AMZ_RESTORE], "ongoing-request=\"true\"");
    assert_eq!(healed.mod_time, latest.mod_time, "the fields are copied onto the latest version itself");
}

#[test]
fn a_journal_entry_of_a_type_this_release_does_not_write_is_revised_by_its_bytes_alone() {
    // The journal names a type this release never writes and cannot decode. Its revision is
    // then its bytes and nothing else, and its header stays exactly as the drive stored it.
    let journal = XlMetaV2Version { type_: VersionType(4), ..Default::default() };
    let stored = XlMetaV2ShallowVersion {
        header: XlMetaV2VersionHeader { type_: VersionType(4), mod_time: 1_700_000_000_000_000_000, ..Default::default() },
        meta: journal.marshal_msg(Vec::new()).unwrap(),
    };

    let revision = version_revision(&stored, XL_META_VERSION);
    assert_eq!(revision.header, stored.header, "the header of a version nobody can decode is not rewritten");
    assert!(revision == version_revision(&stored, XL_META_VERSION), "the same bytes always give the same revision");

    let mut other = stored.clone();
    other.meta.push(0);
    assert!(revision.digest != version_revision(&other, XL_META_VERSION).digest, "different bytes are another revision");
}

#[test]
fn a_journal_entry_of_a_type_this_release_does_not_write_has_no_read_quorum() {
    use s3lite_ctx::Ctx;

    let set = crate::restore_generation_tests::erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let quorum = VersionQuorum {
        erasure: &set,
        ctx: &ctx,
        object: ObjectRef::new("reports", "report.csv"),
        drive_count: 4,
    };

    let journal = XlMetaV2Version { type_: VersionType(4), ..Default::default() };
    let stored = XlMetaV2ShallowVersion {
        header: XlMetaV2VersionHeader { type_: VersionType(4), ..Default::default() },
        meta: journal.marshal_msg(Vec::new()).unwrap(),
    };
    assert_eq!(quorum.read_quorum(&stored, XL_META_VERSION), 5, "a journal entry that is no object version names no quorum: every drive has to be read");
}

#[test]
fn an_object_version_that_records_no_erasure_layout_has_no_read_quorum() {
    // A drive can hold an xl.meta that decodes and is of the object type yet records no
    // erasure layout at all, every field of it absent. It is no object anyone can read, so
    // the quorum says more drives than there are instead of naming a number.
    use s3lite_ctx::Ctx;

    let set = crate::restore_generation_tests::erasure_set(vec![None; 4]);
    let ctx = Ctx::background();
    let quorum = VersionQuorum {
        erasure: &set,
        ctx: &ctx,
        object: ObjectRef::new("reports", "report.csv"),
        drive_count: 4,
    };

    let no_layout = XlMetaV2Version {
        type_: OBJECT_TYPE,
        object_v2: Some(Box::new(XlMetaV2Object { mod_time: 1_700_000_000_000_000_000, ..Default::default() })),
        ..Default::default()
    };
    let stored = XlMetaV2ShallowVersion {
        header: XlMetaV2VersionHeader { type_: OBJECT_TYPE, mod_time: 1_700_000_000_000_000_000, ..Default::default() },
        meta: no_layout.marshal_msg(Vec::new()).unwrap(),
    };
    assert_eq!(quorum.read_quorum(&stored, XL_META_VERSION), 5, "metadata with no erasure layout cannot say how many drives hold the object");
}

#[test]
fn a_part_size_list_with_no_entries_revises_as_the_version_that_has_none() {
    // A drive stores the part sizes as a nil list when the version has none and as an empty
    // list when it wrote one and it came out empty; both are the same revision, so the
    // digest drops an empty list before encoding.
    let object = |sizes: Option<Vec<i64>>| XlMetaV2Version {
        type_: OBJECT_TYPE,
        object_v2: Some(Box::new(XlMetaV2Object {
            mod_time: 1_700_000_000_000_000_000,
            erasure_m: 2,
            erasure_n: 2,
            erasure_index: 1,
            erasure_dist: vec![1, 2],
            part_actual_sizes: sizes.map(Into::into).unwrap_or_default(),
            ..Default::default()
        })),
        ..Default::default()
    };
    let stored = |version: XlMetaV2Version| XlMetaV2ShallowVersion {
        header: XlMetaV2VersionHeader { type_: OBJECT_TYPE, mod_time: 1_700_000_000_000_000_000, ..Default::default() },
        meta: version.marshal_msg(Vec::new()).unwrap(),
    };

    let empty_list = version_revision(&stored(object(Some(Vec::new()))), XL_META_VERSION);
    let no_list = version_revision(&stored(object(None)), XL_META_VERSION);
    assert!(empty_list == no_list, "an empty list of part sizes is the version that has none");

    let one_size = version_revision(&stored(object(Some(vec![4]))), XL_META_VERSION);
    assert!(one_size.digest != no_list.digest, "a version that did record a part size is another revision");
}

#[test]
fn the_revision_of_a_delete_marker_follows_the_marker_it_carries() {
    let marker = |change: &dyn Fn(&mut XlMetaV2DeleteMarker)| {
        let mut content = XlMetaV2DeleteMarker::default();
        change(&mut content);
        let version = XlMetaV2Version {
            type_: DELETE_TYPE,
            delete_marker: Some(Box::new(content)),
            ..Default::default()
        };
        XlMetaV2ShallowVersion {
            header: XlMetaV2VersionHeader {
                type_: DELETE_TYPE,
                mod_time: 1_700_000_000,
                ..Default::default()
            },
            meta: version.marshal_msg(Vec::new()).unwrap(),
        }
    };
    let written = version_revision(&marker(&|_| {}), XL_META_VERSION);
    assert!(written == version_revision(&marker(&|_| {}), XL_META_VERSION), "the same marker revises the same way");
    assert_ne!(written.digest, version_revision(&marker(&|content| content.mod_time = 1_800_000_000), XL_META_VERSION).digest, "the time the marker was written is part of the revision");
    assert_ne!(written.digest, version_revision(&marker(&|content| content.version_id = [7; 16]), XL_META_VERSION).digest, "and so is the version id of the marker itself");

    // A marker written by a peer carries system metadata (the replica status fields), and that
    // map is a section of the revision of its own.
    let shared = |status: &str| {
        marker(&|content| {
            content.meta_sys.insert("x-amz-replication-status".into(), status.as_bytes().to_vec());
        })
    };
    let completed = version_revision(&shared("COMPLETED"), XL_META_VERSION);
    assert!(completed == version_revision(&shared("COMPLETED"), XL_META_VERSION), "the same marker metadata revises the same way");
    assert_ne!(written.digest, completed.digest, "a marker that carries replica metadata is another revision");
    assert_ne!(completed.digest, version_revision(&shared("PENDING"), XL_META_VERSION).digest, "the metadata itself is compared, not only its presence");
}

#[test]
fn a_version_that_announces_a_type_it_does_not_carry_revises_only_its_own_bytes() {
    for type_ in [OBJECT_TYPE, DELETE_TYPE, LEGACY_TYPE] {
        let filled = XlMetaV2Version {
            type_,
            object_v1: (type_ == LEGACY_TYPE).then(|| Box::new(XlMetaV1Object::default())),
            object_v2: (type_ == OBJECT_TYPE).then(|| Box::new(XlMetaV2Object::default())),
            delete_marker: (type_ == DELETE_TYPE).then(|| Box::new(XlMetaV2DeleteMarker::default())),
            ..Default::default()
        };
        // A drive whose stored metadata lost the body of the version keeps the header it was written with.
        let mut stored = filled.header();
        stored.signature = [7, 7, 7, 7];
        stored.ec_n = 9;
        stored.ec_m = 3;
        let bare = XlMetaV2Version { type_, ..Default::default() };
        let shallow = XlMetaV2ShallowVersion { header: stored.clone(), meta: bare.encode_msg(Vec::new()) };
        let key = version_revision(&shallow, XL_META_VERSION);
        assert_eq!(key.header, stored, "the stored header of a version with no content of its type is kept as stored");

        let filled_shallow = XlMetaV2ShallowVersion { header: stored.clone(), meta: filled.encode_msg(Vec::new()) };
        assert_ne!(
            key.digest,
            version_revision(&filled_shallow, XL_META_VERSION).digest,
            "a missing content is not revised as an empty one"
        );
    }
}
