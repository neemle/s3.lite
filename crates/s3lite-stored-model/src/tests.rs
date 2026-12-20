use crate::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DataDirectory, DeleteMarker, Erasure, Journal, LegacyObject,
    LegacyVersion, Listed, MetadataError, ObjectVersion, Parts, ShardCounts, UnreadableVersion, Version, VersionEntry,
    VersionFlags, VersionId, VersionKind,
};

#[test]
fn every_refusal_says_what_it_refuses() {
    let said = [
        (MetadataError::Unrecognized, "not a version metadata record"),
        (MetadataError::OlderForm, "version metadata record of an older form"),
        (MetadataError::NewerForm, "version metadata record of a newer form"),
        (MetadataError::Corrupt("checksum"), "corrupt version metadata: checksum"),
        (MetadataError::Invalid("part size"), "invalid version: part size"),
        (MetadataError::TooManyVersions, "too many versions of one object"),
        (MetadataError::Refused("msgp: words".into()), "msgp: words"),
        (MetadataError::Damaged, "damaged version metadata"),
    ];
    for (error, text) in said {
        assert_eq!(error.to_string(), text);
    }
}

fn object() -> ObjectVersion {
    ObjectVersion {
        id: VersionId([4; 16]),
        data_dir: DataDirId([5; 16]),
        erasure: Erasure {
            coding: CodingAlgorithm::ReedSolomon,
            checksum: ChecksumAlgorithm::HighwayStreaming,
            data_shards: 1,
            parity_shards: 0,
            block_size: 1,
            shard_index: 1,
            distribution: vec![1],
        },
        parts: Parts::default(),
        size: 0,
        modified_ns: 6,
        system: Some(vec![(b"key".to_vec(), b"value".to_vec())]),
        user: None,
    }
}

fn legacy() -> Version {
    let version = LegacyVersion {
        id: VersionId([1; 16]),
        modified_ns: 5,
        object: LegacyObject {
            data_dir: b"legacy".to_vec(),
            ..LegacyObject::default()
        },
        body: Vec::new(),
    };
    Version::Legacy(Box::new(version))
}

fn unreadable() -> Version {
    Version::Unreadable(UnreadableVersion {
        id: VersionId([3; 16]),
        modified_ns: 8,
        kind: VersionKind::DeleteMarker,
        reason: MetadataError::Corrupt("value"),
        body: Vec::new(),
    })
}

#[test]
fn every_kind_of_version_answers_for_itself() {
    let object = Version::Object(Box::new(object()));
    assert_eq!((object.id(), object.modified_ns()), (VersionId([4; 16]), 6));
    assert_eq!((object.kind(), object.system().len()), (VersionKind::Object, 1));
    assert_eq!(object.data_dir(), Some(DataDirectory::Id(DataDirId([5; 16]))));
    let marker = Version::DeleteMarker(DeleteMarker::new(VersionId([2; 16]), 7));
    assert_eq!((marker.id(), marker.modified_ns()), (VersionId([2; 16]), 7));
    assert_eq!((marker.kind(), marker.system().len()), (VersionKind::DeleteMarker, 0));
    assert_eq!(marker.data_dir(), None);
}

#[test]
fn legacy_and_unreadable_versions_answer_for_themselves() {
    let legacy = legacy();
    assert_eq!((legacy.id(), legacy.modified_ns()), (VersionId([1; 16]), 5));
    assert_eq!((legacy.kind(), legacy.system().len()), (VersionKind::Legacy, 0));
    assert_eq!(legacy.data_dir(), Some(DataDirectory::Named(b"legacy".to_vec())));
    let unreadable = unreadable();
    assert_eq!((unreadable.id(), unreadable.modified_ns()), (VersionId([3; 16]), 8));
    assert_eq!(
        (unreadable.kind(), unreadable.system().len()),
        (VersionKind::DeleteMarker, 0)
    );
    assert_eq!(unreadable.data_dir(), None);
}

#[test]
fn a_journal_finds_a_version_by_its_id() {
    let version = Version::DeleteMarker(DeleteMarker::new(VersionId([2; 16]), 5));
    let entry = VersionEntry {
        listed: Listed::of(&version),
        version,
        fingerprint: [0; 4],
        flags: VersionFlags::default(),
        shards: ShardCounts::default(),
        writer_stamp: 0,
        carried: None,
    };
    let journal = Journal {
        versions: vec![entry.clone()],
        inline: Vec::new(),
        inline_tail: Vec::new(),
    };
    assert_eq!(journal.find(VersionId([2; 16])), Some(&entry));
    assert_eq!(journal.find(VersionId([3; 16])), None);
}

#[test]
fn a_revision_is_a_free_version_by_its_flag_alone() {
    let revision = |flags| crate::Revision {
        id: VersionId([1; 16]),
        modified_ns: 1,
        kind: 1,
        fingerprint: [0; 4],
        flags,
        shards: ShardCounts::default(),
        digest: [0; 32],
    };
    assert!(revision(1).is_free_version());
    assert!(revision(0b101).is_free_version());
    assert!(!revision(0).is_free_version());
    assert!(!revision(0b110).is_free_version());
}
