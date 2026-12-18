use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirectory, ObjectVersion, Parts, Version, VersionId};

use super::support::{PREFIX, TIME, codec, internal, journal, object, other_prefix, pair, sealed, wrap};
use s3lite_v1_meta::{V1MetadataFormat, V1Naming};

fn encoded(parts: Parts) -> Vec<u8> {
    let built = ObjectVersion {
        parts,
        ..object(1, TIME)
    };
    codec().encode(&journal(vec![wrap(built)])).unwrap()
}

fn holds(record: &[u8], wanted: &[u8]) -> bool {
    record.windows(wanted.len()).any(|window| window == wanted)
}

#[test]
fn a_new_object_without_parts_has_an_empty_client_size_array() {
    assert!(holds(&encoded(Parts::default()), b"PartASizes\x90"));
}

#[test]
fn a_nil_client_size_array_is_read_and_kept() {
    for parts in [Parts::default(), object(1, TIME).parts] {
        let record = encoded(Parts {
            client_sizes: None,
            ..parts
        });
        assert!(holds(&record, b"PartASizes\xc0"));
        let read = codec().decode(&record).unwrap();
        assert_eq!(codec().encode(&read).unwrap(), record);
    }
}

fn vendor_record() -> Vec<u8> {
    let naming = V1Naming::new(other_prefix(), Vec::new());
    let writer = V1MetadataFormat::new(naming, 10, super::support::now);
    let mut built = object(1, TIME);
    let vendor = other_prefix().replace("-internal-", "-meta-");
    built.user = Some(vec![pair(&format!("{vendor}color"), "blue")]);
    built.system = Some(vec![pair(&format!("{}crc", other_prefix()), "1")]);
    let mut journal = s3lite_stored_model::Journal::default();
    journal.versions.push(writer.seal(wrap(built), 7).unwrap());
    writer.encode(&journal).unwrap()
}

#[test]
fn a_read_version_has_its_keys_in_the_write_spelling() {
    let record = vendor_record();
    let read = codec().decode(&record).unwrap();
    let Version::Object(found) = &read.versions[0].version else {
        panic!("object")
    };
    assert_eq!(found.user, Some(vec![pair("x-s3lite-meta-color", "blue")]));
    assert_eq!(found.system, Some(vec![internal("crc", "1")]));
    assert_eq!(codec().encode(&read).unwrap(), record);
}

#[test]
fn an_update_of_a_read_version_leaves_one_value_for_a_key() {
    let mut read = codec().decode(&vendor_record()).unwrap();
    let Version::Object(mut found) = read.versions[0].version.clone() else {
        panic!("object")
    };
    for (key, value) in found.user.iter_mut().flatten() {
        if key == b"x-s3lite-meta-color" {
            *value = b"red".to_vec();
        }
    }
    codec().add(&mut read, sealed(Version::Object(found))).unwrap();
    assert_eq!(read.versions[0].version.system().len(), 1);
    let Version::Object(kept) = &read.versions[0].version else {
        panic!("object")
    };
    assert_eq!(kept.user, Some(vec![pair("x-s3lite-meta-color", "red")]));
}

#[test]
fn part_lists_of_any_length_are_read_and_kept() {
    let parts = object(1, TIME).parts;
    let short = [
        Parts {
            client_sizes: Some(Vec::new()),
            ..parts.clone()
        },
        Parts {
            stored_sizes: Vec::new(),
            ..parts.clone()
        },
        Parts {
            client_sizes: Some(vec![1, 2]),
            ..parts
        },
    ];
    for parts in short {
        let record = encoded(parts.clone());
        let read = codec().decode(&record).unwrap();
        let Version::Object(found) = &read.versions[0].version else {
            panic!("{parts:?}")
        };
        assert_eq!(found.parts, parts);
    }
}

fn sharing(change: impl FnOnce(&mut ObjectVersion)) -> Option<DataDirectory> {
    let mut other = object(2, TIME - 1);
    other.data_dir = object(1, TIME).data_dir;
    change(&mut other);
    let mut built = journal(vec![wrap(object(1, TIME)), wrap(other)]);
    codec()
        .remove(&mut built, VersionId([1; 16]))
        .unwrap()
        .unwrap()
        .unreferenced_data_dir
}

#[test]
fn only_object_versions_that_use_the_directory_share_it() {
    assert_eq!(sharing(|_| ()), None);
    assert!(sharing(|other| other.system = Some(vec![internal("inline-data", "true")])).is_some());
    assert!(sharing(|other| other.system = Some(vec![internal("transition-status", "complete")])).is_some());
}

#[test]
fn a_codec_of_the_other_spelling_reads_the_default_one() {
    let naming = V1Naming::new(other_prefix(), vec![PREFIX.to_string()]).read_as(PREFIX);
    let alternate = V1MetadataFormat::new(naming, 10, super::support::now);
    let read = alternate.decode(&vendor_record()).unwrap();
    assert_eq!(read.versions[0].version.system(), [internal("crc", "1")]);
}
