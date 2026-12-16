use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{InlineData, Journal, Version};

use super::support::{TIME, codec, container, file, from_hex, journal, marker, object, pieces, wrap};

fn names(data_dir: u8, id: u8) -> Vec<Vec<u8>> {
    let dashed = |byte: u8| {
        let pair = format!("{byte:02x}");
        [4, 2, 2, 2, 6].map(|count| pair.repeat(count)).join("-").into_bytes()
    };
    vec![dashed(data_dir), dashed(id)]
}

fn written(journal: &Journal) -> Vec<u8> {
    codec().encode(journal).unwrap()
}

fn held(record: &[u8]) -> Option<Vec<Vec<u8>>> {
    codec().decode_written(record).map(|(_, names)| names)
}

#[test]
fn a_record_as_written_names_the_data_of_its_objects() {
    let journal = journal(vec![wrap(object(1, TIME)), marker(2, TIME), wrap(object(0, TIME))]);
    let mut expected = names(101, 1);
    expected.extend([names(100, 0).remove(0), b"null".to_vec()]);
    let (read, found) = codec().decode_written(&written(&journal)).unwrap();
    assert_eq!(found, expected);
    assert_eq!(written(&read), written(&journal));
}

#[test]
fn a_record_that_would_not_be_written_back_the_same_is_left_to_the_caller() {
    let record = written(&journal(vec![wrap(object(1, TIME))]));
    let entries = pieces(&record);
    assert_eq!(held(b"not metadata"), None);
    assert_eq!(held(&file(3, 2, &entries)), None, "an older version of the bodies");
    assert_eq!(held(&file(3, 3, &entries)), Some(names(101, 1)));
    assert_eq!(
        held(&container(&[3, 3, 0], &[2])),
        None,
        "an inline section of an unknown form"
    );
}

#[test]
fn a_version_that_is_not_stored_as_written_is_left_to_the_caller() {
    let mut entries = pieces(&written(&journal(vec![wrap(object(1, TIME))])));
    let other = pieces(&written(&journal(vec![marker(1, TIME)]))).remove(0);

    let mut contradicting = entries.clone();
    contradicting[0].1 = other.1;
    assert_eq!(
        held(&file(3, 3, &contradicting)),
        None,
        "a body of another kind than the header"
    );

    let mut longer = entries.clone();
    longer[0].1.push(0xc0);
    assert_eq!(held(&file(3, 3, &longer)), None, "a body with bytes behind it");

    entries[0].1 = vec![0x80];
    assert_eq!(held(&file(3, 3, &entries)), None, "a body that cannot be read");

    let legacy = from_hex(include_str!("../../tests/fixtures/legacy_entry.hex"));
    let stored = codec().decode(&legacy).unwrap();
    assert!(matches!(stored.versions[0].version, Version::Legacy(_)));
    assert_eq!(held(&written(&stored)), None, "an older form of object");
}

#[test]
fn an_inline_entry_whose_name_is_not_text_is_left_to_the_caller() {
    let mut journal = journal(vec![wrap(object(1, TIME))]);
    journal.inline = vec![InlineData {
        key: vec![0xff],
        shard: vec![1],
    }];
    assert_eq!(held(&written(&journal)), None);
}
