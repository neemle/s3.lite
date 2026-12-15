//! Node 1D part 1: what a reader of the drive format record accepts and refuses.

use super::support::{bytes, drive, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DriveFormat, LayoutError, PoolKind};

const RECORD: &str = concat!(
    r#"{"version":"1","format":"xl","id":"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88","#,
    r#""xl":{"version":"3","this":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
    r#""sets":[["9fda9dc5-898a-4bc9-af3d-72f3128280b5","f182e48f-447a-42a0-b661-c6d579248e7c"]],"#,
    r#""distributionAlgo":"SIPMOD+PARITY"}}"#,
);
const DEPLOYMENT: &str = "ec71db4e-b81d-4b28-b8b6-3882b0ba8a88";
const THIS: &str = "\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\"";
const SETS: &str = concat!(
    r#""sets":[["9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
    r#""f182e48f-447a-42a0-b661-c6d579248e7c"]]"#,
);

fn decode(record: &[u8]) -> Result<DriveFormat, LayoutError> {
    layout("").decode_format(record)
}

/// The record with one spot replaced; the spot must be there.
fn altered(from: &str, to: &str) -> Result<DriveFormat, LayoutError> {
    assert!(RECORD.contains(from), "{from}");
    decode(RECORD.replacen(from, to, 1).as_bytes())
}

fn corrupted(outcome: Result<DriveFormat, LayoutError>) -> bool {
    matches!(outcome, Err(LayoutError::CorruptedFormat(_)))
}

#[test]
fn the_record_the_damage_cases_start_from_is_sound() {
    assert!(decode(RECORD.as_bytes()).is_ok());
}

#[test]
fn unknown_members_are_passed_over_also_when_repeated() {
    let sound = decode(RECORD.as_bytes());
    for (from, to) in [
        ("{\"version\"", "{\"extra\":{\"a\":[1,null]},\"extra\":null,\"version\""),
        ("\"this\":", "\"extra\":true,\"extra\":[],\"this\":"),
    ] {
        assert_eq!(altered(from, to), sound, "{to}");
    }
}

#[test]
fn the_order_of_members_and_white_space_do_not_matter() {
    assert!(
        altered(
            "{\"version\":\"1\",\"format\":\"xl\",",
            " {\n \"format\" : \"xl\", \"version\":\"1\", "
        )
        .is_ok()
    );
    let spaced = format!("{RECORD} \r\n\t ");
    assert!(decode(spaced.as_bytes()).is_ok());
}

#[test]
fn a_known_member_given_twice_is_refused() {
    for member in [
        "\"version\":\"1\",",
        "\"format\":\"xl\",",
        "\"id\":\"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88\",",
        "\"version\":\"3\",",
        "\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\",",
    ] {
        assert!(corrupted(altered(member, &member.repeat(2))), "{member}");
    }
    assert!(corrupted(altered("}}", "},\"xl\":{}}")));
    assert!(corrupted(altered("}}", ",\"sets\":[]}}")));
    assert!(corrupted(altered("}}", ",\"distributionAlgo\":\"SIPMOD\"}}")));
}

#[test]
fn a_known_member_that_is_null_or_of_another_type_is_refused() {
    for (from, to) in [
        ("\"version\":\"1\"", "\"version\":null"),
        ("\"version\":\"1\"", "\"version\":1"),
        ("\"format\":\"xl\"", "\"format\":null"),
        ("\"id\":\"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88\"", "\"id\":null"),
        ("\"version\":\"3\"", "\"version\":null"),
        (THIS, "\"this\":null"),
        (THIS, "\"this\":7"),
        (SETS, "\"sets\":null"),
        (SETS, "\"sets\":[null]"),
        (SETS, "\"sets\":[[null]]"),
        (SETS, "\"sets\":[\"a\"]"),
        ("\"distributionAlgo\":\"SIPMOD+PARITY\"", "\"distributionAlgo\":null"),
    ] {
        assert!(corrupted(altered(from, to)), "{to}");
    }
    assert!(corrupted(decode(br#"{"version":"1","format":"xl","xl":null}"#)));
}

#[test]
fn the_wrapper_version_and_format_must_be_there_under_their_own_names() {
    assert!(corrupted(altered("\"version\":\"1\"", "\"Version\":\"1\"")));
    assert!(corrupted(altered("\"format\"", "\"Format\"")));
}

#[test]
fn a_record_without_its_layout_version_is_of_an_unknown_form() {
    for (from, to) in [("\"xl\":{", "\"XL\":{"), ("\"version\":\"3\"", "\"Version\":\"3\"")] {
        assert_eq!(altered(from, to), Err(LayoutError::UnknownFormat), "{to}");
    }
}

#[test]
fn a_missing_identity_or_set_list_reads_as_empty_and_gives_no_position() {
    let format = layout("");
    for (from, to) in [
        ("\"this\"", "\"This\""),
        ("\"sets\"", "\"Sets\""),
        (THIS, "\"this\":\"\""),
    ] {
        let read = altered(from, to).unwrap();
        assert!(read.this.0.is_empty() || read.sets.is_empty(), "{to}");
        assert_eq!(format.position(&read), Err(LayoutError::InconsistentDrive), "{to}");
    }
}

#[test]
fn a_missing_distribution_is_accepted() {
    let read = altered("\"distributionAlgo\"", "\"distributionalgo\"").unwrap();
    assert_eq!(read.distribution, None);
    let empty = altered("SIPMOD+PARITY", "").unwrap();
    assert_eq!(empty.distribution, None);
}

#[test]
fn a_missing_or_empty_deployment_reads_as_none() {
    for (from, to) in [("\"id\"", "\"ID\""), (DEPLOYMENT, "")] {
        assert_eq!(altered(from, to).unwrap().deployment, None, "{to}");
    }
}

/// The text is kept as it is. A text that is no UUID names no 16 bytes: they are all zero, and a server does not start
/// on such a record.
#[test]
fn a_deployment_is_a_uuid_in_any_of_its_text_forms_and_keeps_its_text() {
    let uuids = [
        "EC71DB4E-B81D-4B28-B8B6-3882B0BA8A88",
        "ec71db4eb81d4b28b8b63882b0ba8a88",
        "{ec71db4e-b81d-4b28-b8b6-3882b0ba8a88}",
        "urn:uuid:ec71db4e-b81d-4b28-b8b6-3882b0ba8a88",
        "URN:UUID:EC71DB4E-B81D-4B28-B8B6-3882B0BA8A88",
    ];
    let others = [
        "x",
        " ",
        "ec71db4e-b81d-4b28-b8b6-3882b0ba8a8",
        "{ec71db4eb81d4b28b8b63882b0ba8a88}",
    ];
    let named = uuids.map(|spelled| (spelled, bytes(DEPLOYMENT)));
    for (spelled, expected) in named.into_iter().chain(others.map(|spelled| (spelled, [0; 16]))) {
        let read = altered(DEPLOYMENT, spelled).unwrap();
        let id = read.deployment.clone().unwrap();
        assert_eq!((id.text.as_str(), id.bytes), (spelled, expected));
        let written = layout("").encode_format(&read).unwrap();
        assert_eq!(decode(&written), Ok(read), "{spelled}");
    }
}

#[test]
fn drive_identities_are_text_compared_byte_for_byte() {
    for spelled in ["9FDA9DC5-898A-4BC9-AF3D-72F3128280B5", "{first}", "x"] {
        let this = format!("\"this\":\"{spelled}\"");
        let read = altered(THIS, &this).unwrap();
        assert_eq!(read.this, drive(spelled));
        assert_eq!(layout("").position(&read), Err(LayoutError::InconsistentDrive));
    }
}

#[test]
fn the_format_value_is_not_checked_against_the_sets() {
    let single = altered("\"format\":\"xl\"", "\"format\":\"xl-single\"").unwrap();
    assert_eq!(single.kind, PoolKind::SingleDrive);
    assert_eq!(single.sets[0].len(), 2);
    for sets in [
        "\"sets\":[]",
        "\"sets\":[[]]",
        "\"sets\":[[\"a\"],[\"b\"]]",
        "\"sets\":[[\"a\",\"a\"],[\"b\"]]",
    ] {
        assert!(altered(SETS, sets).is_ok(), "{sets}");
    }
}

#[test]
fn a_record_that_is_not_one_json_object_is_refused() {
    let cut = &RECORD[..RECORD.len() - 1];
    let twice = format!("{RECORD}{RECORD}");
    let trailing = format!("{RECORD}x");
    let marked = format!("\u{feff}{RECORD}");
    for record in [cut, &twice, &trailing, &marked, "", "null", "[]", "\"xl\"", "{}"] {
        assert!(corrupted(decode(record.as_bytes())), "{record}");
    }
    assert!(corrupted(decode(&[0xff, 0xfe, 0x00])));
}

/// Only the record itself has to be an object: the pool may be written as an array of its members in their order, the
/// last ones left out.
#[test]
fn an_array_in_place_of_an_object_is_refused() {
    let listed = r#"["1","xl","",["3","a",[],"SIPMOD"]]"#;
    assert!(corrupted(decode(listed.as_bytes())));
    let pool = |members: &str| format!(r#"{{"version":"1","format":"xl-single","id":"","xl":{members}}}"#);
    let whole = decode(pool(r#"["3","a",[["a"]],"SIPMOD"]"#).as_bytes()).unwrap();
    assert_eq!((whole.this.0.as_str(), whole.sets.len()), ("a", 1));
    assert!(whole.distribution.is_some());
    let short = decode(pool(r#"["3","a"]"#).as_bytes()).unwrap();
    assert!(short.sets.is_empty() && short.distribution.is_none());
    for members in [r#"["3","a",[["a"]],"SIPMOD","more"]"#, r#"["3",null]"#] {
        assert!(corrupted(decode(pool(members).as_bytes())), "{members}");
    }
}

/// An unknown distribution is not refused: the record then names none, like an empty one.
#[test]
fn values_outside_the_specification_are_refused() {
    assert!(corrupted(altered("\"format\":\"xl\"", "\"format\":\"fs\"")));
    assert!(corrupted(altered("\"format\":\"xl\"", "\"format\":\"XL\"")));
    for unknown in ["sipmod+parity", "XXHASH"] {
        let read = altered("SIPMOD+PARITY", unknown).unwrap();
        assert_eq!(read.distribution, None, "{unknown}");
    }
}

#[test]
fn an_unknown_form_is_told_apart_from_damage() {
    for (from, to) in [
        ("\"version\":\"1\"", "\"version\":\"2\""),
        ("\"version\":\"3\"", "\"version\":\"4\""),
        ("\"version\":\"3\"", "\"version\":\"\""),
    ] {
        assert_eq!(altered(from, to), Err(LayoutError::UnknownFormat), "{to}");
    }
}

#[test]
fn the_older_layout_versions_are_refused_as_older() {
    let second = altered("\"version\":\"3\"", "\"version\":\"2\"");
    assert_eq!(second, Err(LayoutError::OlderFormat));
    let first = concat!(
        r#"{"version":"1","format":"xl","xl":{"version":"1","drive":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
        r#""jbod":["9fda9dc5-898a-4bc9-af3d-72f3128280b5","f182e48f-447a-42a0-b661-c6d579248e7c"]}}"#,
    );
    assert_eq!(decode(first.as_bytes()), Err(LayoutError::OlderFormat));
}
