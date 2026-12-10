use super::*;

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
