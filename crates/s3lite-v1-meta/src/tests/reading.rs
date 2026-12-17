//! The reads of a version through the port against the server's own reading of the same record: the same answer, the
//! same error and its words, for the records the server writes, every older form and records nothing writes.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfoRequest, StorageError, is_indexed_meta_v2};

use super::reading_support::{
    ID_A, ID_B, NANOS, TEXT_A, TEXT_B, Version, agree, agree_damaged, bin, block, body, compare, damaged, drive,
    header, list, map, marker_body, number, object_body, object_fields, older, section, text, texts, versions_map,
};
use super::support::container;
use crate::stored::read::guarded;

const SYSTEM: [(&str, &str); 11] = [
    ("x-amz-storage-class", "STANDARD"),
    ("x-s3lite-internal-tier-free-marker", ""),
    ("x-s3lite-internal-inline-data", "true"),
    ("x-s3lite-internal-transition-status", "complete"),
    ("x-s3lite-internal-transitioned-object", "far"),
    ("x-s3lite-internal-transitioned-versionID", "7"),
    ("x-s3lite-internal-transition-tier", "cold"),
    ("x-s3lite-internal-crc", "sum"),
    ("x-s3lite-internal-tier-free-versionID", "gone"),
    ("x-s3lite-internal-replication-status", "arn:x=PENDING;"),
    ("plain", "not internal"),
];
const USER: [(&str, &str); 4] = [
    ("content-type", "text/plain"),
    ("x-amz-storage-class", "STANDARD"),
    ("X-Amz-Meta-X-Amz-Unencrypted-Content-Md5", "hidden"),
    (
        "x-amz-restore",
        "ongoing-request=\"false\", expiry-date=\"Mon, 01 Jan 2035 00:00:00 GMT\"",
    ),
];
const PURGED: [(&str, &str); 3] = [
    ("x-s3lite-internal-purgestatus", "arn:x=PENDING;"),
    ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
    ("x-s3lite-internal-crc", ""),
];
const FREE: [(&str, &str); 4] = [
    ("x-s3lite-internal-free-version", ""),
    ("x-s3lite-internal-transition-tier", "cold"),
    ("x-s3lite-internal-transitioned-object", "far"),
    ("x-s3lite-internal-transitioned-versionID", "7"),
];
const REPLICATED: [(&str, &str); 3] = [
    ("x-s3lite-internal-replica-status", "REPLICA"),
    ("x-s3lite-internal-replica-timestamp", "2024-01-02T03:04:05+02:00"),
    ("x-s3lite-internal-replication-status", "arn:x=COMPLETED;"),
];

fn object(id: [u8; 16], modified: i64) -> Version {
    let head = header(3, id, modified, 1, 6);
    (head, object_body(id, &SYSTEM, &USER))
}

fn marker(id: [u8; 16], modified: i64, system: &[(&str, &str)], flags: u8) -> Version {
    (header(3, id, modified, 2, flags), marker_body(id, modified, system))
}

fn indexed(versions: &[Version]) -> Vec<u8> {
    let names = [TEXT_A, "null", "77777777-7777-7777-7777-777777777777"];
    container(&block(3, 3, versions), &section(&names))
}

/// Histories: a marker over objects, free versions before and behind them, only free versions, none.
fn histories() -> Vec<Vec<Version>> {
    let free = |id, at| marker(id, at, &FREE, 1);
    vec![
        vec![marker(ID_B, NANOS + 1, &REPLICATED, 0), object(ID_A, NANOS)],
        vec![object(ID_A, NANOS + 1), object([0; 16], NANOS), object(ID_B, 0)],
        vec![(
            header(3, ID_B, 5, 1, 2),
            object_body(ID_B, &PURGED, &[("x-amz-storage-class", "REDUCED_REDUNDANCY")]),
        )],
        vec![free(ID_B, NANOS + 1), object(ID_A, NANOS), free([3; 16], 1)],
        vec![free(ID_A, NANOS + 1), free(ID_B, NANOS)],
        Vec::new(),
    ]
}

#[test]
fn a_record_of_the_current_form_is_read_as_the_server_reads_it() {
    for (at, versions) in histories().iter().enumerate() {
        agree(&indexed(versions), &format!("history {at}"));
    }
}

#[test]
fn every_older_container_is_read_as_the_server_reads_it() {
    for (at, versions) in histories().iter().enumerate() {
        let bodies: Vec<Vec<u8>> = versions.iter().map(|(_, body)| body.clone()).collect();
        for minor in [0, 1, 2] {
            let record = older(minor, &versions_map(&bodies), &section(&[TEXT_A]));
            agree(&record, &format!("history {at}, minor {minor}"));
        }
    }
}

#[test]
fn every_form_of_header_and_body_is_read_as_the_server_reads_it() {
    for headers in 0..=4 {
        for bodies in 0..=4 {
            let head = header(headers.clamp(1, 3), ID_B, NANOS, 2, 0);
            let versions = vec![(head, marker_body(ID_B, NANOS, &REPLICATED))];
            let record = container(&block(headers, bodies, &versions), &[]);
            agree(&record, &format!("headers {headers}, bodies {bodies}"));
        }
    }
}

/// Bodies no server writes: a type without its record, no type, columns that do not fit, a version of the first form.
fn odd_bodies() -> Vec<Vec<u8>> {
    let mut found = vec![
        body(1, "DelObj", map(&[])),
        body(2, "V2Obj", map(&[])),
        body(3, "V2Obj", map(&[])),
        body(0, "V2Obj", map(&[])),
        body(9, "V2Obj", map(&[])),
        body(1, "V2Obj", vec![0xc0]),
        body(1, "V2Obj", map(&[])),
        body(2, "DelObj", map(&[])),
        body(3, "V1Obj", map(&[])),
        body(3, "V1Obj", first_form("1.0.1")),
        body(3, "V1Obj", first_form("9")),
    ];
    for short in ["PartSizes", "PartASizes", "PartETags", "PartIdx"] {
        let mut fields = object_fields(ID_B, &[], &[]);
        let at = fields.iter().position(|(name, _)| *name == short).unwrap();
        fields[at].1 = list(&[number(1)]);
        if short == "PartETags" || short == "PartIdx" {
            fields[at].1 = list(&[bin(b"x")]);
        }
        found.push(body(1, "V2Obj", map(&fields)));
        fields[at].1 = vec![0xc0];
        found.push(body(1, "V2Obj", map(&fields)));
    }
    found
}

fn first_form(version: &str) -> Vec<u8> {
    let erasure = map(&[("DataBlocks", number(2)), ("ParityBlocks", number(2))]);
    map(&[
        ("Version", text(version)),
        ("Format", text("xl")),
        ("Erasure", erasure),
        ("Meta", texts(&[("etag", "abc")])),
        ("DataDir", text("legacy")),
    ])
}

#[test]
fn bodies_nothing_writes_are_read_as_the_server_reads_them() {
    for (at, odd) in odd_bodies().into_iter().enumerate() {
        let record = indexed(&[(header(3, ID_B, NANOS, 1, 0), odd.clone())]);
        agree(&record, &format!("odd body {at}"));
        for minor in [0, 2] {
            let record = older(minor, &versions_map(&[odd.clone()]), &[]);
            agree(&record, &format!("odd body {at}, minor {minor}"));
        }
    }
}

#[test]
fn every_damage_of_a_checksummed_record_is_read_as_the_server_reads_it() {
    let versions = [marker(ID_A, NANOS + 1, &FREE, 1), object(ID_B, NANOS)];
    let written = block(3, 1, &versions);
    for (case, payload) in damaged(&written) {
        agree_damaged(&container(&payload, &[]), &case);
    }
    let bodies: Vec<Vec<u8>> = versions.iter().map(|(_, body)| body.clone()).collect();
    for minor in [0, 2] {
        for (case, payload) in damaged(&versions_map(&bodies)) {
            agree_damaged(&older(minor, &payload, &[]), &format!("minor {minor}, {case}"));
        }
    }
}

#[test]
fn every_damage_of_a_container_and_of_its_inline_data_is_read_as_the_server_reads_it() {
    let versions = [object(ID_A, NANOS)];
    let inline = section(&[TEXT_A, "77777777-7777-7777-7777-777777777777"]);
    let written = block(3, 3, &versions);
    for (case, section) in damaged(&inline) {
        compare(&container(&written, &section), "", false, true, &case);
    }
    let whole = container(&written, &inline);
    for (case, record) in damaged(&whole[..20]) {
        let record = [&record[..], &whole[20..]].concat();
        agree_damaged(&record, &case);
    }
    for length in 0..whole.len() {
        agree_damaged(&whole[..length], &format!("cut to {length}"));
    }
}

#[test]
fn the_oldest_document_and_other_bytes_are_read_by_the_reader_of_the_older_forms() {
    let json = br#"{"version":"1.0.1","format":"xl","stat":{"size":3},"erasure":{"data":2,"parity":2}}"#;
    for record in [&json[..], b"nothing", b"XL2 \x02\x00\x00\x00\x00", b""] {
        agree(record, &String::from_utf8_lossy(record));
    }
}

/// The keys an internal entry can stand under, in every order, beside each other.
fn aliased(name: &str, values: [&'static str; 3]) -> Vec<Vec<(String, &'static str)>> {
    let keys = ["x-minio-internal-", "x-other-internal-", PREFIXED];
    let orders = [[0, 1, 2], [2, 0, 1], [1, 2, 0], [0, 2, 1], [1, 0, 2], [2, 1, 0]];
    let entry = |at: usize| (format!("{}{name}", keys[at]), values[at]);
    let mut found: Vec<Vec<_>> = orders.iter().map(|order| order.map(entry).to_vec()).collect();
    found.extend([vec![entry(0), entry(1)], vec![entry(1), entry(0)], vec![entry(1)]]);
    found
}

const PREFIXED: &str = "x-s3lite-internal-";

#[test]
fn a_key_beside_its_alias_is_looked_up_as_the_server_does() {
    let times = [
        "2024-01-02T03:04:05+02:00",
        "2024-02-02T03:04:05+03:00",
        "2016-12-31T23:59:60.5+00:00",
    ];
    let names = [
        ("replica-timestamp", times),
        ("replication-timestamp", times),
        ("transition-status", ["complete", "pending", "other"]),
        ("transition-tier", ["a", "b", "c"]),
    ];
    for (name, values) in names {
        for entries in aliased(name, values) {
            let system: Vec<(&str, &str)> = entries.iter().map(|(key, value)| (key.as_str(), *value)).collect();
            let free = [&system[..], &[FREE[0]]].concat();
            for body in [marker_body(ID_B, NANOS, &free), object_body(ID_B, &system, &system)] {
                for bodies in [0, 1, 2] {
                    let version = (header(3, ID_B, NANOS, 2, 0), body.clone());
                    let record = container(&block(3, bodies, &[version]), &[]);
                    compare(&record, TEXT_B, true, false, &format!("{entries:?}"));
                }
                let record = older(2, &versions_map(&[body]), &[]);
                compare(&record, TEXT_B, true, false, &format!("older {entries:?}"));
            }
        }
    }
}

#[test]
fn a_decoded_journal_converts_only_the_name_the_server_looks_up() {
    let time = "2024-01-02T03:04:05+02:00";
    for entries in aliased("replica-timestamp", [time; 3]) {
        let system: Vec<(&str, &str)> = entries.iter().map(|(key, value)| (key.as_str(), *value)).collect();
        let version = (header(3, ID_B, NANOS, 2, 0), marker_body(ID_B, NANOS, &system));
        let record = container(&block(3, 1, &[version]), &[]);
        let journal = drive().decode(&record).unwrap();
        let found = journal.versions[0].version.system().iter();
        let converted: Vec<&[u8]> = found
            .filter(|(_, value)| value.as_slice() == b"2024-01-02T01:04:05Z")
            .map(|(key, _)| key.as_slice())
            .collect();
        assert_eq!(converted.len(), 1, "{entries:?}");
        assert!(converted[0].ends_with(b"replica-timestamp"), "{entries:?}");
    }
}

fn request(version_id: &str, all_parts: bool) -> FileInfoRequest<'_> {
    FileInfoRequest {
        volume: "photos",
        path: "obj",
        version_id,
        incl_free_vers: false,
        all_parts,
    }
}

#[test]
fn a_read_without_parts_has_none() {
    let record = indexed(&[object(ID_A, NANOS)]);
    let (metadata, _) = is_indexed_meta_v2(&record).unwrap();
    let server = metadata.unwrap().to_file_info("photos", "obj", "", false).unwrap();
    let found = drive().file_info(&record, &request("", false), false).unwrap();
    assert!(found.parts.is_empty() && server.parts.is_empty());
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        serde_json::to_value(server).unwrap()
    );
}

#[test]
fn a_reader_that_panics_names_a_corrupt_file() {
    let error = guarded(&|| panic!("a record nothing foresaw")).unwrap_err();
    assert_eq!(error.to_string(), StorageError::FileCorrupt.to_string());
}

#[test]
fn the_user_metadata_of_every_s3_client_keeps_its_namespace() {
    let naming = crate::V1Naming::new(super::support::PREFIX, vec!["x-amz-internal-".to_string()])
        .read_as(super::support::PREFIX);
    let format = crate::V1MetadataFormat::new(naming, 10, super::support::now);
    let user = [("x-amz-meta-a", "one"), ("x-other-meta-a", "two")];
    let version = (header(3, ID_B, NANOS, 1, 0), object_body(ID_B, &[], &user));
    let found = format
        .file_info(&indexed(&[version]), &request("", true), false)
        .unwrap();
    let mut keys: Vec<&String> = found.metadata.keys().collect();
    keys.sort();
    assert_eq!(keys, ["x-amz-meta-a", "x-other-meta-a"]);
}
