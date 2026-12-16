use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, StoredRecord};

use super::support::{TIME, codec, container, file, journal, marker, object, pieces, wrap};

fn written(versions: Vec<s3lite_stored_model::Version>) -> Vec<u8> {
    codec().encode(&journal(versions)).unwrap()
}

fn read(record: &[u8]) -> Option<StoredRecord> {
    codec().read_stored(record).unwrap()
}

fn refusal(record: &[u8]) -> String {
    codec().read_stored(record).unwrap_err().to_string()
}

fn names(record: &[u8]) -> Result<Vec<String>, MetadataError> {
    codec().stored_names(&read(record).unwrap())
}

fn dashed(byte: u8) -> String {
    let pair = format!("{byte:02x}");
    [4, 2, 2, 2, 6].map(|count| pair.repeat(count)).join("-")
}

/// A record of no version with the given section of inline data.
fn holding(section: &[u8]) -> StoredRecord {
    read(&container(&[3, 3, 0], section)).unwrap()
}

fn section(keys: &[&[u8]]) -> Vec<u8> {
    let start = msgp::append_map_header(vec![1], keys.len() as u32);
    keys.iter().fold(start, |out, key| {
        msgp::append_bytes(msgp::append_string_from_bytes(out, key), b"shard")
    })
}

/// The section after the entries none of `kept` names are dropped.
fn dropped(keys: &[&[u8]], kept: &[&str]) -> Option<Vec<u8>> {
    let kept: Vec<String> = kept.iter().map(ToString::to_string).collect();
    let written = codec().drop_unreferenced(&holding(&section(keys)), &kept)?;
    Some(read(&written).unwrap().inline)
}

#[test]
fn the_versions_of_a_record_name_their_data() {
    let record = written(vec![wrap(object(1, TIME)), marker(2, TIME), wrap(object(0, TIME))]);
    let expected = [dashed(101), dashed(1), dashed(100), "null".to_string()];
    assert_eq!(names(&record).unwrap(), expected);
}

#[test]
fn a_record_that_is_not_indexed_stays_with_the_caller() {
    for record in [&b"not metadata"[..], b"XL2 ", b"XL2 \x01\x00\x03\x00", b"XL2 1   x"] {
        assert_eq!(read(record), None);
    }
    for record in [&b"XL2 \x01\x00\x02\x00x"[..], b"XL2 \x02\x00\x03\x00x"] {
        assert_eq!(read(record), None);
    }
}

#[test]
fn a_damaged_container_is_refused_as_the_server_refuses_it() {
    let record = written(vec![wrap(object(1, TIME))]);
    let mut changed = record.clone();
    changed[20] ^= 1;
    assert_eq!(codec().read_stored(&changed), Err(MetadataError::Damaged));
    assert!(codec().read_stored(&record[..12]).is_err());
    let end = record.len() - 5;
    assert!(codec().read_stored(&record[..end]).is_err());
    assert!(refusal(&container(&[4, 3, 0], &[])).contains("Unknown xl header version 4"));
    assert!(refusal(&container(&[3, 4, 0], &[])).contains("Unknown xl meta version 4"));
    assert!(refusal(&container(&[3, 3, 0xff], &[])).contains("Negative version count -1"));
    assert_eq!(
        codec().read_stored(&container(&[3, 3, 9], &[])),
        Err(MetadataError::Damaged)
    );
    for block in [
        &[][..],
        &[3],
        &[3, 3],
        &[3, 3, 1, 0, 0, 0, 0],
        &[3, 3, 1, 0xc4, 0, 0, 0],
    ] {
        assert!(codec().read_stored(&container(block, &[])).is_err(), "{block:?}");
    }
}

#[test]
fn a_version_the_server_writes_again_stays_with_the_caller() {
    let entries = pieces(&written(vec![marker(1, TIME)]));
    assert_eq!(read(&file(3, 1, &entries)), None);
    assert!(read(&file(3, 2, &entries)).is_some());
    let mut compressed = pieces(&written(vec![wrap(object(1, TIME))]));
    assert!(read(&file(3, 2, &compressed)).is_some());
    compressed[0].1 = b"PartIdx-Internal-compression\xc4\x15klauspost/compress/s2".to_vec();
    assert_eq!(read(&file(3, 2, &compressed)), None);
    assert!(read(&file(3, 3, &compressed)).is_some());
}

/// A header of the given form with every field it has.
fn header(form: u8) -> Vec<u8> {
    let fields = [4, 5, 7][usize::from(form) - 1];
    let mut out = msgp::append_array_header(Vec::new(), fields);
    out = msgp::append_bytes(out, &[9; 16]);
    out = msgp::append_int64(out, 5);
    if form > 1 {
        out = msgp::append_bytes(out, &[1, 2, 3, 4]);
    }
    out.extend_from_slice(&[9, 0x80 - 1]);
    if form == 3 {
        out.extend_from_slice(&[2, 4]);
    }
    out
}

#[test]
fn a_header_of_every_form_keeps_what_it_says() {
    for form in 1..=3 {
        let record = read(&file(form, 3, &vec![(header(form), vec![0x80])])).unwrap();
        let found = record.versions[0].header;
        assert_eq!(
            (found.id, found.modified_ns, found.kind, found.flags),
            ([9; 16], 5, 9, 0x7f)
        );
        assert_eq!(found.signature, if form > 1 { [1, 2, 3, 4] } else { [0; 4] });
        assert_eq!((found.parity, found.data), if form == 3 { (2, 4) } else { (0, 0) });
    }
}

#[test]
fn a_header_the_server_refuses_is_refused_with_its_words() {
    let entries = |header: Vec<u8>| vec![(header, vec![0x80])];
    assert_eq!(refusal(&file(0, 3, &entries(header(1)))), "unknown xlHeaderVersion: 0");
    assert_eq!(
        refusal(&file(3, 3, &entries(header(2)))),
        "msgp: wanted array of size 7; got 5"
    );
    for form in 1..=3 {
        let whole = header(form);
        for length in 0..whole.len() {
            let cut = entries(whole[..length].to_vec());
            assert!(codec().read_stored(&file(form, 3, &cut)).is_err(), "{form} {length}");
        }
    }
}

#[test]
fn only_the_bodies_of_versions_that_are_not_delete_markers_are_read() {
    let with = |kind: u8, body: &[u8]| {
        let mut entry = header(3);
        let at = entry.len() - 4;
        entry[at] = kind;
        names(&file(3, 3, &vec![(entry, body.to_vec())]))
    };
    assert_eq!(with(2, &[0xc1]), Ok(Vec::new()));
    assert_eq!(with(9, &[0x80]), Ok(Vec::new()));
    assert!(matches!(with(9, &[0xc1]), Err(MetadataError::Refused(_))));
    let nil = |what: &str| Err(MetadataError::Refused(format!("obj.{what} unexpectedly nil")));
    assert_eq!(with(1, &[0x80]), nil("ObjectV2"));
    assert_eq!(with(1, b"\x81\xa5V2Obj\xc0"), nil("ObjectV2"));
    assert_eq!(with(3, &[0x80]), nil("ObjectV1"));
    let zero = dashed(0);
    assert_eq!(with(1, b"\x81\xa5V2Obj\x80"), Ok(vec![zero, "null".to_string()]));
    assert_eq!(
        with(3, b"\x81\xa5V1Obj\x81\xa7DataDir\xa3old"),
        Ok(vec!["old".to_string()])
    );
    assert_eq!(with(3, b"\x81\xa5V1Obj\x80"), Ok(vec![String::new()]));
}

#[test]
fn a_sound_section_of_inline_data_is_kept_byte_for_byte() {
    let mut sound = section(&[b"kept"]);
    sound.push(0xc1);
    assert_eq!(holding(&sound).inline, sound);
    assert_eq!(holding(&[]).inline, Vec::<u8>::new());
}

#[test]
fn a_damaged_section_of_inline_data_is_repaired() {
    assert!(holding(&[2, 0x80]).inline.is_empty());
    assert!(holding(&[1, 0xc1]).inline.is_empty());
    let mut cut = section(&[b"kept", b"lost"]);
    cut.truncate(cut.len() - 1);
    assert_eq!(holding(&cut).inline, section(&[b"kept"]));
    assert_eq!(holding(&section(&[b"kept", b""])).inline, section(&[b"kept"]));
    assert!(holding(&section(&[b""])).inline.is_empty());
}

#[test]
fn only_entries_no_name_refers_to_are_dropped() {
    assert_eq!(
        dropped(&[b"kept", b"gone"], &["kept", "absent"]),
        Some(section(&[b"kept"]))
    );
    assert_eq!(dropped(&[b"kept"], &["kept"]), None);
    assert_eq!(dropped(&[b"gone"], &[]), Some(Vec::new()));
}

#[test]
fn a_name_that_is_not_text_goes_only_among_many() {
    let few: [&[u8]; 2] = [b"a", b"\xff"];
    assert_eq!(dropped(&few, &["a"]), None);
    let many: [&[u8]; 7] = [b"a", b"b", b"c", b"d", b"e", b"f", b"\xff"];
    assert_eq!(dropped(&many, &["a"]), Some(section(&[b"a"])));
}
