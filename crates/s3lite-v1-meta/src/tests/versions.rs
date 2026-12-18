//! The versions of a record listed through the port against the listers of the server: the same answers, the same
//! errors and their words, for the records the server writes, every older form and records nothing writes.
use super::reading::{FREE, SYSTEM, USER, aliased, histories, indexed, marker, object, odd_bodies};
use s3lite_ports::ports::metadata::VersionsFailure;
use s3lite_types::cmd::StorageError;
use super::reading_support::{
    ID_A, ID_B, NANOS, TEXT_A, Version, bin, block, body, damaged, header, map, marker_body, number, object_body,
    object_fields, older, section, text, texts, versions_map,
};
use super::support::{container, other_prefix};
use super::versions_support::{compare_listed, compare_listing};

fn bodies_of(versions: &[Version]) -> Vec<Vec<u8>> {
    versions.iter().map(|(_, body)| body.clone()).collect()
}

#[test]
fn a_record_of_the_current_form_lists_as_the_server_lists_it() {
    for (at, versions) in histories().iter().enumerate() {
        compare_listed(&indexed(versions), &format!("history {at}"));
    }
}

#[test]
fn every_older_container_lists_as_the_server_lists_it() {
    for (at, versions) in histories().iter().enumerate() {
        for minor in [0, 1, 2] {
            let record = older(minor, &versions_map(&bodies_of(versions)), &section(&[TEXT_A]));
            compare_listed(&record, &format!("history {at}, minor {minor}"));
        }
    }
}

#[test]
fn every_form_of_header_and_body_lists_as_the_server_lists_it() {
    for headers in 0..=4 {
        for bodies in 0..=4 {
            let head = header(headers.clamp(1, 3), ID_B, NANOS, 2, 0);
            let versions = vec![(head, marker_body(ID_B, NANOS, &FREE))];
            compare_listing(&container(&block(headers, bodies, &versions), &[]), &format!("{headers}, {bodies}"));
        }
    }
}

fn typed(kind: i64) -> Vec<u8> {
    map(&[("Type", number(kind))])
}

/// Bodies that leave out what their type asks for, after versions that hold it.
fn leaking() -> Vec<Vec<Vec<u8>>> {
    let (full, plain) = (object_body(ID_A, &SYSTEM, &USER), marker_body(ID_B, NANOS, &FREE));
    let stray = body(2, "V1Obj", map(&[("Version", text("1.0.1"))]));
    vec![
        vec![full.clone(), typed(1)],
        vec![plain.clone(), typed(2)],
        vec![plain.clone(), typed(1), full.clone()],
        vec![full.clone(), typed(3)],
        vec![stray.clone(), typed(3)],
        vec![full.clone(), stray, plain.clone()],
        vec![typed(2), plain],
        vec![typed(0), full],
    ]
}

#[test]
fn a_version_read_over_the_one_before_it_lists_as_the_server_lists_it() {
    for (at, bodies) in leaking().iter().enumerate() {
        let versions: Vec<_> = bodies.iter().map(|body| (header(3, ID_A, NANOS, 1, 0), body.clone())).collect();
        compare_listing(&indexed(&versions), &format!("leak {at}"));
        for minor in [0, 2] {
            compare_listing(&older(minor, &versions_map(bodies), &[]), &format!("leak {at}, minor {minor}"));
        }
    }
}

#[test]
fn bodies_nothing_writes_list_as_the_server_lists_them() {
    let after = [object_body(ID_A, &SYSTEM, &USER), marker_body(ID_B, NANOS, &FREE)];
    for (at, odd) in odd_bodies().into_iter().enumerate() {
        for next in &after {
            let versions = [odd.clone(), next.clone()].map(|body| (header(3, ID_A, NANOS, 1, 0), body));
            compare_listing(&indexed(&versions), &format!("odd body {at}"));
            compare_listing(&indexed(&[versions[1].clone(), versions[0].clone()]), &format!("odd body {at} last"));
        }
        for minor in [0, 2] {
            compare_listing(&older(minor, &versions_map(&[odd.clone()]), &[]), &format!("odd {at}, minor {minor}"));
        }
    }
}

#[test]
fn every_damage_of_a_checksummed_record_lists_as_the_server_lists_it() {
    let versions = [marker(ID_A, NANOS + 1, &FREE, 1), object(ID_B, NANOS)];
    for (case, payload) in damaged(&block(3, 1, &versions)) {
        compare_listing(&container(&payload, &[]), &case);
    }
    for minor in [0, 2] {
        for (case, payload) in damaged(&versions_map(&bodies_of(&versions))) {
            compare_listing(&older(minor, &payload, &[]), &format!("minor {minor}, {case}"));
        }
    }
}

#[test]
fn every_cut_of_a_container_lists_as_the_server_lists_it() {
    let whole = indexed(&[object(ID_A, NANOS), marker(ID_B, NANOS + 1, &FREE, 1)]);
    for length in 0..whole.len() {
        compare_listing(&whole[..length], &format!("cut to {length}"));
    }
    for (case, record) in damaged(&whole[..20]) {
        compare_listing(&[&record[..], &whole[20..]].concat(), &case);
    }
}

#[test]
fn the_oldest_document_and_other_bytes_list_by_the_reader_of_the_older_forms() {
    let json = br#"{"version":"1.0.1","format":"xl","stat":{"size":3},"erasure":{"data":2,"parity":2}}"#;
    for record in [&json[..], b"nothing", b"XL2 \x02\x00\x00\x00\x00", b"XL2 \x01\x00\x09\x00\x00", b""] {
        compare_listing(record, &String::from_utf8_lossy(record));
    }
}

#[test]
fn a_key_beside_its_alias_lists_as_the_server_lists_it() {
    let time = "2024-01-02T03:04:05+02:00";
    for (name, values) in [("replica-timestamp", [time; 3]), ("transition-tier", ["a", "b", "c"])] {
        for entries in aliased(name, values) {
            let system: Vec<(&str, &str)> = entries.iter().map(|(key, value)| (key.as_str(), *value)).collect();
            let free = [&system[..], &[FREE[0]]].concat();
            for body in [marker_body(ID_B, NANOS, &free), object_body(ID_B, &system, &system)] {
                for bodies in [0, 1, 2] {
                    let version = (header(3, ID_B, NANOS, 2, 0), body.clone());
                    compare_listing(&container(&block(3, bodies, &[version]), &[]), &format!("{entries:?}"));
                }
                compare_listing(&older(2, &versions_map(&[body]), &[]), &format!("older {entries:?}"));
            }
        }
    }
}

#[test]
fn user_metadata_of_every_namespace_with_duplicates_lists_as_the_server_lists_it() {
    let vendor = other_prefix().replace("-internal-", "-meta-");
    let (vendor_key, upper) = (format!("{vendor}c"), format!("{}C", vendor.to_ascii_uppercase()));
    let namespaces = [
        ("x-amz-meta-a", "1"),
        ("X-Amz-Meta-A", "2"),
        ("x-s3lite-meta-b", "3"),
        (vendor_key.as_str(), "4"),
        (upper.as_str(), "5"),
        ("x-amz-meta-a", "6"),
        ("content-type", "text/plain"),
    ];
    for take in 1..=namespaces.len() {
        let user = &namespaces[..take];
        let versions = [ID_A, ID_B].map(|id| (header(3, id, NANOS, 1, 0), object_body(id, &SYSTEM, user)));
        compare_listed(&indexed(&versions), &format!("{take} entries"));
        compare_listed(&indexed(&[versions[0].clone(), versions[0].clone()]), "the same version twice");
    }
}

#[test]
fn fields_nobody_knows_list_as_the_server_lists_them() {
    let mut fields = object_fields(ID_A, &SYSTEM, &USER);
    fields.push(("Unknown", bin(b"x")));
    fields.insert(3, ("Nested", map(&[("deeper", texts(&[("k", "v")]))])));
    let extra = map(&[
        ("Type", number(1)),
        ("Extra", number(7)),
        ("V2Obj", map(&fields)),
        ("v", number(1_710_000_000)),
    ]);
    let versions = [(header(3, ID_A, NANOS, 1, 0), extra)];
    compare_listed(&indexed(&versions), "unknown fields");
}

#[test]
fn a_version_the_server_takes_for_invalid_is_refused_as_the_server_refuses_it() {
    let bad = [
        ("EcAlgo", 0),
        ("EcAlgo", 99),
        ("CSumAlgo", 0),
        ("CSumAlgo", 99),
        ("EcM", 0),
        ("EcM", 1),
        ("MTime", 0),
        ("MTime", -5),
    ];
    for (name, value) in bad {
        let mut fields = object_fields(ID_A, &[], &[]);
        let at = fields.iter().position(|(known, _)| *known == name).unwrap();
        fields[at].1 = number(value);
        let version = (header(3, ID_A, NANOS, 1, 0), body(1, "V2Obj", map(&fields)));
        compare_listing(&indexed(&[version.clone()]), &format!("{name} {value}"));
        compare_listing(&older(2, &versions_map(&[version.1]), &[]), &format!("older {name} {value}"));
    }
    for modified in [0, -1] {
        let version = (header(3, ID_B, NANOS, 2, 0), marker_body(ID_B, modified, &[]));
        compare_listing(&indexed(&[version]), &format!("marker {modified}"));
    }
}

#[test]
fn a_reader_of_a_document_that_panics_names_a_corrupt_file() {
    let found = crate::stored::listing::unwound_document(&|| panic!("a document nothing foresaw"));
    let Err(VersionsFailure::List(error)) = found else { panic!("a panic is a failure of the listing") };
    assert_eq!(error.to_string(), StorageError::FileCorrupt.to_string());
}

#[test]
fn a_version_without_any_shards_is_refused_as_the_server_refuses_it() {
    let mut fields = object_fields(ID_A, &[], &[]);
    for name in ["EcM", "EcN"] {
        let at = fields.iter().position(|(known, _)| *known == name).unwrap();
        fields[at].1 = number(0);
    }
    let version = (header(3, ID_A, NANOS, 1, 0), body(1, "V2Obj", map(&fields)));
    compare_listing(&indexed(&[version.clone()]), "no shards");
    compare_listing(&older(2, &versions_map(&[version.1]), &[]), "older, no shards");
}
