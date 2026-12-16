//! The values of stored data through their public face: what each version answers, what a journal finds, which
//! defaults a record starts from and how a refusal reads.

use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DataDirectory, DeleteMarker, Distribution, Erasure, Journal,
    LayoutError, LegacyObject, LegacyTime, LegacyVersion, Listed, MetadataError, ObjectVersion, Parts, SetHash,
    ShardCounts, ShardError, UnreadableVersion, Version, VersionEntry, VersionFlags, VersionId, VersionKind,
};

fn entries(key: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![(key.as_bytes().to_vec(), b"value".to_vec())]
}

fn object(system: Option<Vec<(Vec<u8>, Vec<u8>)>>) -> Version {
    let erasure = Erasure {
        coding: CodingAlgorithm::ReedSolomon,
        checksum: ChecksumAlgorithm::HighwayStreaming,
        data_shards: 2,
        parity_shards: 2,
        block_size: 1 << 20,
        shard_index: 1,
        distribution: vec![1, 2, 3, 4],
    };
    Version::Object(Box::new(ObjectVersion {
        id: VersionId([1; 16]),
        data_dir: DataDirId([9; 16]),
        erasure,
        parts: Parts::default(),
        size: 5,
        modified_ns: 10,
        system,
        user: None,
    }))
}

fn legacy() -> Version {
    let object = LegacyObject {
        data_dir: b"old-dir".to_vec(),
        ..LegacyObject::default()
    };
    Version::Legacy(Box::new(LegacyVersion {
        id: VersionId([3; 16]),
        modified_ns: 30,
        object,
        body: vec![],
    }))
}

fn unreadable() -> Version {
    Version::Unreadable(UnreadableVersion {
        id: VersionId([4; 16]),
        modified_ns: 40,
        kind: VersionKind::Object,
        reason: MetadataError::NewerForm,
        body: vec![1],
    })
}

fn marker() -> Version {
    Version::DeleteMarker(DeleteMarker::new(VersionId([2; 16]), 20))
}

#[test]
fn every_version_answers_its_identity_time_kind_and_data_directory() {
    let cases = [
        (
            object(None),
            1,
            10,
            VersionKind::Object,
            Some(DataDirectory::Id(DataDirId([9; 16]))),
        ),
        (marker(), 2, 20, VersionKind::DeleteMarker, None),
        (
            legacy(),
            3,
            30,
            VersionKind::Legacy,
            Some(DataDirectory::Named(b"old-dir".to_vec())),
        ),
        (unreadable(), 4, 40, VersionKind::Object, None),
    ];
    for (version, id, modified_ns, kind, data_dir) in cases {
        let listed = Listed {
            id: VersionId([id; 16]),
            modified_ns,
            kind,
        };
        assert_eq!(Listed::of(&version), listed);
        assert_eq!(version.data_dir(), data_dir);
    }
}

#[test]
fn only_objects_and_delete_markers_carry_system_entries() {
    assert_eq!(object(Some(entries("a"))).system(), entries("a"));
    assert!(object(None).system().is_empty());
    let mut with_entries = DeleteMarker::new(VersionId::default(), 0);
    assert_eq!(
        with_entries.system,
        Some(vec![]),
        "a new marker holds an empty set, not none"
    );
    with_entries.system = Some(entries("b"));
    assert_eq!(Version::DeleteMarker(with_entries.clone()).system(), entries("b"));
    with_entries.system = None;
    assert!(Version::DeleteMarker(with_entries).system().is_empty());
    assert!(legacy().system().is_empty());
    assert!(unreadable().system().is_empty());
}

#[test]
fn a_journal_finds_a_version_by_its_identity() {
    let entry = |version: Version| VersionEntry {
        listed: Listed::of(&version),
        version,
        fingerprint: [0; 4],
        flags: VersionFlags::default(),
        shards: ShardCounts::default(),
        writer_stamp: 0,
        carried: None,
    };
    let journal = Journal {
        versions: vec![entry(marker()), entry(legacy())],
        ..Journal::default()
    };
    let found = journal.find(VersionId([3; 16])).map(|entry| entry.listed.kind);
    assert_eq!(found, Some(VersionKind::Legacy));
    assert_eq!(journal.find(VersionId([8; 16])), None);
}

#[test]
fn records_start_from_the_values_an_absent_field_stands_for() {
    let parts = Parts::default();
    assert_eq!(parts.client_sizes, Some(vec![]));
    assert_eq!(
        (
            parts.etags,
            parts.indexes,
            parts.numbers.len(),
            parts.stored_sizes.len()
        ),
        (None, None, 0, 0)
    );
    let zero_time = LegacyTime {
        seconds: -62_135_596_800,
        nanos: 0,
    };
    assert_eq!(LegacyTime::default(), zero_time);
    assert_eq!(LegacyObject::default().modified, zero_time);
}

#[test]
fn each_distribution_places_keys_by_its_set_hash() {
    assert_eq!(Distribution::SipHashParity.set_hash(), SetHash::SipHash);
    assert_eq!(Distribution::SipHash.set_hash(), SetHash::SipHash);
    assert_eq!(Distribution::Crc32.set_hash(), SetHash::Crc32);
}

#[test]
fn a_metadata_refusal_says_what_is_wrong_with_the_record() {
    let cases = [
        (MetadataError::Unrecognized, "not a version metadata record"),
        (MetadataError::OlderForm, "version metadata record of an older form"),
        (MetadataError::NewerForm, "version metadata record of a newer form"),
        (MetadataError::Corrupt("tail"), "corrupt version metadata: tail"),
        (MetadataError::Invalid("size"), "invalid version: size"),
        (MetadataError::TooManyVersions, "too many versions of one object"),
        (MetadataError::Refused("msgp: words".into()), "msgp: words"),
        (MetadataError::Damaged, "damaged version metadata"),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_shard_refusal_says_what_could_not_be_served() {
    assert_eq!(ShardError::Invalid("why").to_string(), "invalid shard request: why");
    let too_few = ShardError::TooFewShards { sound: 1, needed: 2 };
    assert_eq!(too_few.to_string(), "1 sound shards, 2 needed");
}

#[test]
fn a_layout_refusal_reads_as_the_drive_error_it_stands_for() {
    let cases = [
        (LayoutError::InvalidVolume, "volume not found"),
        (LayoutError::InvalidPath, "file access denied"),
        (LayoutError::NameTooLong, "file name too long"),
        (LayoutError::KeyTooLong, "object name too long"),
        (LayoutError::MalformedUploadId, "malformed upload id"),
        (LayoutError::InvalidPartNumber, "invalid part number"),
        (LayoutError::InvalidVendorName, "invalid vendor name"),
        (LayoutError::InvalidInternalPrefix, "invalid internal metadata prefix"),
        (
            LayoutError::ForeignSystemDirectory,
            "a drive holds the system directory of another product",
        ),
        (LayoutError::TwoSystemDirectories, "drives hold two system directories"),
        (LayoutError::UnreadableRecord("why".to_string()), "why"),
        (LayoutError::NoDriveIdentity, "no drive identity"),
        (LayoutError::OfflineDrive, "drive is offline"),
        (LayoutError::UnlistedDrive, "drive is in no set"),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}
