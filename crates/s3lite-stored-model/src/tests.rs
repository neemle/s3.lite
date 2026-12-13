use crate::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DeleteMarker, Erasure, Journal, LegacyVersion, MetadataError,
    ObjectVersion, Parts, Version, VersionEntry, VersionFlags, VersionId,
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
    ];
    for (error, text) in said {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_legacy_version_has_no_system_entries_and_no_data_directory() {
    let legacy = Version::Legacy(LegacyVersion {
        id: VersionId([1; 16]),
        modified_ns: 5,
        body: Vec::new(),
    });
    assert_eq!((legacy.id(), legacy.modified_ns()), (VersionId([1; 16]), 5));
    assert!(legacy.system().is_empty());
    assert_eq!(legacy.data_dir(), None);
}

#[test]
fn a_journal_finds_a_version_by_its_id() {
    let version = Version::DeleteMarker(DeleteMarker {
        id: VersionId([2; 16]),
        modified_ns: 5,
        system: None,
    });
    let flags = VersionFlags::default();
    let entry = VersionEntry {
        version,
        fingerprint: [0; 4],
        flags,
        writer_stamp: 0,
    };
    let journal = Journal {
        versions: vec![entry.clone()],
        inline: Vec::new(),
    };
    assert_eq!(journal.find(VersionId([2; 16])), Some(&entry));
    assert_eq!(journal.find(VersionId([3; 16])), None);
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

#[test]
fn every_kind_of_version_answers_for_itself() {
    let object = Version::Object(Box::new(object()));
    assert_eq!((object.id(), object.modified_ns()), (VersionId([4; 16]), 6));
    assert_eq!(object.system().len(), 1);
    assert_eq!(object.data_dir(), Some(DataDirId([5; 16])));
    let system = Some(vec![(b"key".to_vec(), Vec::new())]);
    let marker = Version::DeleteMarker(DeleteMarker {
        id: VersionId([2; 16]),
        modified_ns: 7,
        system,
    });
    assert_eq!((marker.id(), marker.modified_ns()), (VersionId([2; 16]), 7));
    assert_eq!(marker.system().len(), 1);
    assert_eq!(marker.data_dir(), None);
}
