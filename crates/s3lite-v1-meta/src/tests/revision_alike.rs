//! The revision of a version, found by the server's code from the bytes of the record and by the codec from the entry:
//! the same key, so that the quorum of a read tells the same versions apart.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, Revision, ShardCounts, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{
    FileInfo, XL_META_VERSION, XlMetaSettings, XlMetaV2ShallowVersion, XlMetaV2VersionHeader, version_revision,
};

use super::conversions::record as stored;
use super::deleting::{apart, inline};
use super::deleting_state::with_legacy;
use super::deleting_support::{record_of, tiered};
use super::merge_alike::{codec_list, server_list};
use super::support::{TIME, file, internal, object, pair, pieces, wrap};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};
use crate::drive_format;
use crate::rules::rank::Header;

fn shaped(found: &mut FileInfo, label: &str) {
    found.metadata.insert("x-amz-meta-label".to_string(), label.to_string());
    found.metadata.insert("content-type".to_string(), "text/plain".to_string());
}

fn many(setup: XlMetaSettings) -> Vec<u8> {
    let mut labelled = info(FIRST, 500);
    shaped(&mut labelled, "one");
    let mut unsized_parts = info(SECOND, 400);
    unsized_parts.parts[0].actual_size = 0;
    let mut empty_tag = info(THIRD, 300);
    empty_tag.parts[0].e_tag = String::new();
    let infos = [
        labelled,
        unsized_parts,
        empty_tag,
        marker_info("", 250),
        apart(FIRST.replace('1', "4").as_str(), 200),
        inline(SECOND.replace('2', "5").as_str(), 150, 7),
        tiered(THIRD.replace('3', "6").as_str(), 100),
    ];
    record_of(setup, &infos)
}

pub(super) fn expected(version: &s3lite_types::cmd::XlMetaV2ShallowVersion, meta_v: u8) -> Revision {
    let key = version_revision(version, meta_v);
    Revision {
        id: VersionId(key.header.version_id),
        modified_ns: key.header.mod_time,
        kind: key.header.type_.0,
        fingerprint: key.header.signature,
        flags: key.header.flags.0,
        shards: ShardCounts { parity: key.header.ec_n, data: key.header.ec_m },
        digest: key.digest,
    }
}

#[test]
fn the_revision_of_every_version_is_the_one_the_server_finds() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = Some(many(setup));
        let (server, codec) = (server_list(setup, &record), codec_list(setup, &record));
        assert_eq!(server.len(), codec.len());
        for (at, (version, entry)) in server.iter().zip(&codec).enumerate() {
            assert_eq!(drive_format(setup).revision(entry), expected(version, XL_META_VERSION), "the revision at {at}");
        }
    }
}

#[test]
fn the_revisions_of_one_write_on_two_drives_are_equal_and_another_content_is_another_revision() {
    let setup = settings(prefixes()[0], i64::MAX);
    let mut first = info(FIRST, 500);
    first.erasure.index = 1;
    let mut second = first.clone();
    second.erasure.index = 2;
    let mut other = first.clone();
    shaped(&mut other, "other");
    let format = drive_format(setup);
    let revision = |found: &FileInfo| {
        let entries = codec_list(setup, &Some(record_of(setup, std::slice::from_ref(found))));
        format.revision(&entries[0])
    };
    assert_eq!(revision(&first), revision(&second));
    assert_ne!(revision(&first).digest, revision(&other).digest);
}

/// The header the server reads from the one the codec lists the entry under.
fn listed_as_server(entry: &VersionEntry) -> XlMetaV2VersionHeader {
    let mut header = XlMetaV2VersionHeader::default();
    header.unmarshal_msg(&crate::wire::header::encode(&Header::of(entry))).unwrap();
    header
}

fn replicated_marker() -> Version {
    let stamp = |name: &str| internal(name, "2023-01-02T03:04:05.500+02:00");
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(vec![stamp("replica-timestamp"), stamp("replication-timestamp")]),
    };
    Version::DeleteMarker(marker)
}

#[test]
fn the_revision_of_a_version_is_the_one_the_server_finds_from_the_form_the_record_stores_it_in() {
    let setup = settings(prefixes()[0], i64::MAX);
    let format = drive_format(setup);
    for metadata_version in [1, 2, 3] {
        let record = stored(replicated_marker(), 7, metadata_version);
        let version = server_list(setup, &Some(record.clone())).remove(0);
        let entry = format.decode(&record).unwrap().versions.remove(0);
        assert_eq!(format.revision(&entry), expected(&version, metadata_version), "metadata version {metadata_version}");
        assert_eq!(format.revisions(&record).unwrap(), vec![expected(&version, metadata_version)], "of the record");
    }
    // a record of an older container: the server reads its bodies as the first form
    let body = pieces(&stored(replicated_marker(), 7, 3)).remove(0).1;
    let older = [&b"XL2 1   \x81\xa8Versions\x91"[..], &body].concat();
    let entry = format.decode(&older).unwrap().versions.remove(0);
    let shallow = XlMetaV2ShallowVersion { header: listed_as_server(&entry), meta: body };
    assert_eq!(format.revision(&entry), expected(&shallow, 1));
    assert_eq!(format.revisions(&older).unwrap(), vec![expected(&shallow, 1)]);
    assert!(format.revisions(b"not a record").is_err());
}

#[test]
fn the_revision_of_a_version_of_the_first_form_and_of_one_that_cannot_be_read_is_the_one_of_its_bytes() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let format = drive_format(setup);
        let mut broken = pieces(&record_of(setup, &[info(SECOND, 200), info(FIRST, 100)]));
        broken[1].1 = vec![0xc1];
        for (case, record) in [("first form", with_legacy(setup, &[info(FIRST, 100)])), ("unreadable", file(3, 3, &broken))] {
            let versions = server_list(setup, &Some(record.clone()));
            let entries = format.decode(&record).unwrap().versions;
            assert_eq!(versions.len(), entries.len(), "{case}");
            for (version, entry) in versions.iter().zip(&entries) {
                assert_eq!(format.revision(entry), expected(version, XL_META_VERSION), "{case}");
            }
        }
    }
}

/// A marker whose replication time is spelled by two vendors, each with another offset, in the order given.
fn doubly_replicated_marker(spellings: [&str; 2]) -> Version {
    let marker = DeleteMarker {
        id: VersionId([1; 16]),
        modified_ns: TIME,
        system: Some(vec![
            pair(&format!("{}replication-timestamp", spellings[0]), "2023-01-02T03:04:05.500+02:00"),
            pair(&format!("{}replication-timestamp", spellings[1]), "2023-01-02T03:04:05.250-03:00"),
        ]),
    };
    Version::DeleteMarker(marker)
}

#[test]
fn the_revision_of_a_marker_with_two_spellings_of_a_time_is_the_one_the_server_finds_after_it_loads_and_hashes() {
    for prefix in prefixes() {
    let setup = settings(prefix, i64::MAX);
    let format = drive_format(setup);
    let spellings = ["x-minio-internal-", "x-acme-internal-", "x-s3lite-internal-", "x-amz-internal-"];
    for (first, second) in spellings.iter().flat_map(|first| spellings.iter().map(move |second| (first, second))) {
        if first == second {
            continue;
        }
        for metadata_version in [1, 2, 3] {
            let record = stored(doubly_replicated_marker([*first, *second]), 7, metadata_version);
            let version = server_list(setup, &Some(record.clone())).remove(0);
            let entry = format.decode(&record).unwrap().versions.remove(0);
            assert_eq!(
                format.revisions(&record).unwrap().remove(0),
                expected(&version, metadata_version),
                "{first} then {second}, metadata version {metadata_version}: the server hashes [{}], the codec holds [{}]",
                server_times(&version, metadata_version),
                codec_times(&entry)
            );
        }
    }
    }
}

/// What the server reads the times of the version it hashes as, to tell what differs when two revisions do not agree.
fn server_times(shallow: &XlMetaV2ShallowVersion, meta_v: u8) -> String {
    let mut read = s3lite_types::cmd::XlMetaV2Version::default();
    read.unmarshal_v(meta_v, &shallow.meta).unwrap();
    let marker = read.delete_marker.unwrap();
    marker.meta_sys.iter().map(|(key, value)| format!("{key}={}", String::from_utf8_lossy(value))).collect::<Vec<_>>().join(" ")
}

fn codec_times(entry: &VersionEntry) -> String {
    entry
        .version
        .system()
        .iter()
        .map(|(key, value)| format!("{}={}", String::from_utf8_lossy(key), String::from_utf8_lossy(value)))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_revision_of_a_marker_of_an_older_container_is_found_from_the_bytes_as_they_were_read() {
    let setup = settings(prefixes()[0], i64::MAX);
    let format = drive_format(setup);
    let spellings = ["x-minio-internal-", "x-acme-internal-", "x-s3lite-internal-", "x-amz-internal-"];
    for (first, second) in spellings.iter().flat_map(|first| spellings.iter().map(move |second| (first, second))) {
        if first == second {
            continue;
        }
        // the server keeps the bytes as they were read, and turns the first spelling it finds to UTC when it hashes them
        let body = pieces(&stored(doubly_replicated_marker([*first, *second]), 7, 3)).remove(0).1;
        let older = [&b"XL2 1   \x81\xa8Versions\x91"[..], &body].concat();
        let version = server_list(setup, &Some(older.clone())).remove(0);
        assert_eq!(
            format.revisions(&older).unwrap().remove(0),
            expected(&version, 1),
            "{first} then {second}: the server hashes [{}]",
            server_times(&version, 1)
        );
    }
}

#[test]
fn the_revisions_of_a_record_are_found_from_the_keys_it_is_stored_under_whatever_prefix_the_drive_writes() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = many(setup);
        let server = server_list(setup, &Some(record.clone()));
        let revisions = drive_format(setup).revisions(&record).unwrap();
        assert_eq!(revisions.len(), server.len());
        for (at, (version, revision)) in server.iter().zip(&revisions).enumerate() {
            assert_eq!(*revision, expected(version, XL_META_VERSION), "the revision at {at}");
        }
    }
}

#[test]
fn the_revision_of_an_object_is_the_one_the_server_finds_from_every_form_of_the_record() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let format = drive_format(setup);
        for metadata_version in [1, 2, 3] {
            let record = stored(wrap(object(1, TIME)), 7, metadata_version);
            let version = server_list(setup, &Some(record.clone())).remove(0);
            assert_eq!(format.revisions(&record).unwrap(), vec![expected(&version, metadata_version)], "form {metadata_version}");
        }
    }
}
