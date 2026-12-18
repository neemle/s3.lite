//! Node 1D part 1: what a reader of the drive format record accepts and refuses.

use super::support::{drive, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DriveFormat, LayoutError};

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
    matches!(outcome, Err(LayoutError::UnreadableRecord(_)))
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

/// A missing member reads as empty; whether such a record may be used is for the server to judge.
#[test]
fn a_member_that_is_missing_or_under_another_name_reads_as_empty() {
    assert_eq!(altered("\"version\":\"1\"", "\"Version\":\"1\"").unwrap().version, "");
    assert_eq!(altered("\"format\"", "\"Format\"").unwrap().backend, "");
    assert_eq!(altered("\"id\"", "\"ID\"").unwrap().deployment, "");
    assert_eq!(
        altered("\"version\":\"3\"", "\"Version\":\"3\"")
            .unwrap()
            .layout_version,
        ""
    );
    let without_pool = altered("\"xl\":{", "\"XL\":{").unwrap();
    assert_eq!((without_pool.layout_version.as_str(), without_pool.sets.len()), ("", 0));
    assert_eq!(decode(b"{}"), Ok(DriveFormat::default()));
}

#[test]
fn a_missing_identity_or_set_list_gives_no_position() {
    let format = layout("");
    for (from, to, refused) in [
        ("\"this\"", "\"This\"", LayoutError::NoDriveIdentity),
        ("\"sets\"", "\"Sets\"", LayoutError::UnlistedDrive),
        (THIS, "\"this\":\"\"", LayoutError::NoDriveIdentity),
    ] {
        let read = altered(from, to).unwrap();
        assert_eq!(format.position(&read), Err(refused), "{to}");
    }
}

#[test]
fn every_text_is_kept_as_it_is_written() {
    let read = altered(DEPLOYMENT, "no-uuid").unwrap();
    assert_eq!(read.deployment, "no-uuid");
    for (from, to) in [
        ("\"version\":\"1\"", "\"version\":\"2\""),
        ("\"format\":\"xl\"", "\"format\":\"fs\""),
        ("\"version\":\"3\"", "\"version\":\"4\""),
        ("SIPMOD+PARITY", "XXHASH"),
    ] {
        let read = altered(from, to).unwrap();
        let written = layout("").encode_format(&read);
        assert_eq!(written, RECORD.replacen(from, to, 1).into_bytes(), "{to}");
    }
}

#[test]
fn drive_identities_are_text_compared_byte_for_byte() {
    for spelled in ["9FDA9DC5-898A-4BC9-AF3D-72F3128280B5", "{first}", "x"] {
        let this = format!("\"this\":\"{spelled}\"");
        let read = altered(THIS, &this).unwrap();
        assert_eq!(read.this, drive(spelled));
        assert_eq!(layout("").position(&read), Err(LayoutError::UnlistedDrive));
    }
}

#[test]
fn the_format_value_is_not_checked_against_the_sets() {
    let single = altered("\"format\":\"xl\"", "\"format\":\"xl-single\"").unwrap();
    assert_eq!(single.backend, "xl-single");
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
    for record in [cut, &twice, &trailing, &marked, "", "null", "[]", "\"xl\""] {
        assert!(corrupted(decode(record.as_bytes())), "{record}");
    }
    assert!(corrupted(decode(&[0xff, 0xfe, 0x00])));
}

/// The refusal carries what the reader said; a record that ends early reads as the reference words it.
#[test]
fn a_refusal_says_what_was_wrong() {
    let text = |record: &str| decode(record.as_bytes()).unwrap_err().to_string();
    assert_eq!(text(&RECORD[..RECORD.len() - 1]), "unexpected end of JSON input");
    assert_eq!(text(""), "unexpected end of JSON input");
    assert!(text("[]").contains("struct FormatErasureV3"), "{}", text("[]"));
    assert!(text(r#"{"version":1}"#).contains("expected a string"));
    assert!(text(r#"{"xl":7}"#).contains("struct FormatErasureV2Erasure"));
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
    assert_eq!(whole.distribution, "SIPMOD");
    let short = decode(pool(r#"["3","a"]"#).as_bytes()).unwrap();
    assert!(short.sets.is_empty() && short.distribution.is_empty());
    for members in [r#"["3","a",[["a"]],"SIPMOD","more"]"#, r#"["3",null]"#] {
        assert!(corrupted(decode(pool(members).as_bytes())), "{members}");
    }
}

/// What places a drive is read on its own: nothing else of the record is looked at.
#[test]
fn the_identity_of_a_drive_is_read_without_the_rest() {
    let identity = |record: &str| layout("").decode_identity(record.as_bytes());
    let read = identity(RECORD).unwrap();
    let whole = decode(RECORD.as_bytes()).unwrap();
    let wanted = DriveFormat {
        this: whole.this,
        sets: whole.sets,
        distribution: whole.distribution,
        ..DriveFormat::default()
    };
    assert_eq!(read, wanted);
    assert_eq!(identity(r#"{"version":1,"format":null}"#), Ok(DriveFormat::default()));
    assert_eq!(identity("[]"), Ok(DriveFormat::default()));
    assert_eq!(identity(r#"[["a"]]"#).unwrap().this, drive("a"));
    for record in ["", "{", "null", r#"{"xl":{"this":7}}"#] {
        assert!(corrupted(identity(record)), "{record}");
    }
}
