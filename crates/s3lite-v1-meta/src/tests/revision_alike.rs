//! The revision of a version, found by the server's code from the bytes of the record and by the codec from the entry:
//! the same key, so that the quorum of a read tells the same versions apart.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Revision, ShardCounts, VersionId};
use s3lite_types::cmd::{FileInfo, XL_META_VERSION, XlMetaSettings, version_revision};

use super::deleting::{apart, inline};
use super::deleting_support::{record_of, tiered};
use super::merge_alike::{codec_list, server_list};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};
use crate::drive_format;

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

fn expected(version: &s3lite_types::cmd::XlMetaV2ShallowVersion) -> Revision {
    let key = version_revision(version, XL_META_VERSION);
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
            assert_eq!(drive_format(setup).revision(entry), expected(version), "the revision at {at}");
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
