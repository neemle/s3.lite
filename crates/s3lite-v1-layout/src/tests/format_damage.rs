//! Node 1 part 4 and node 4A section 1: records that are damaged, unknown or of another form.

use super::support::layout;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{Distribution, LayoutError};

const RECORD: &str = concat!(
    r#"{"version":"1","format":"xl","id":"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88","#,
    r#""xl":{"version":"3","this":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
    r#""sets":[["9fda9dc5-898a-4bc9-af3d-72f3128280b5","f182e48f-447a-42a0-b661-c6d579248e7c"]],"#,
    r#""distributionAlgo":"SIPMOD+PARITY"}}"#,
);

fn decode(record: &[u8]) -> Result<Distribution, LayoutError> {
    layout("").decode_format(record).map(|read| read.distribution)
}

/// The record with one spot replaced; the spot must be there.
fn altered(from: &str, to: &str) -> Result<Distribution, LayoutError> {
    assert!(RECORD.contains(from), "{from}");
    decode(RECORD.replacen(from, to, 1).as_bytes())
}

fn corrupted(outcome: Result<Distribution, LayoutError>) -> bool {
    matches!(outcome, Err(LayoutError::CorruptedFormat(_)))
}

#[test]
fn the_record_the_damage_cases_start_from_is_sound() {
    assert_eq!(decode(RECORD.as_bytes()), Ok(Distribution::SipHashParity));
}

#[test]
fn members_the_specification_does_not_name_are_passed_over() {
    assert!(altered("{\"version\"", "{\"extra\":{\"a\":[1,null]},\"version\"").is_ok());
    assert!(altered("\"this\":", "\"extra\":true,\"this\":").is_ok());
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
    let spaced = format!("{RECORD}\n  ");
    assert!(decode(spaced.as_bytes()).is_ok());
}

#[test]
fn a_member_given_twice_is_refused() {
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
fn a_member_that_is_missing_or_null_is_refused() {
    for (member, renamed) in [
        ("\"version\":\"1\"", "\"Version\":\"1\""),
        ("\"format\"", "\"Format\""),
        ("\"id\"", "\"ID\""),
        ("\"xl\":{", "\"XL\":{"),
        ("\"version\":\"3\"", "\"Version\":\"3\""),
        ("\"this\"", "\"This\""),
        ("\"sets\"", "\"Sets\""),
        ("\"distributionAlgo\"", "\"distributionalgo\""),
        ("\"version\":\"1\"", "\"version\":null"),
        ("\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\"", "\"this\":null"),
    ] {
        assert!(corrupted(altered(member, renamed)), "{renamed}");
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

#[test]
fn an_array_in_place_of_an_object_is_refused() {
    let listed = r#"["1","xl","",["3","9fda9dc5-898a-4bc9-af3d-72f3128280b5",[],"SIPMOD"]]"#;
    assert!(corrupted(decode(listed.as_bytes())));
    let inner = concat!(
        r#"{"version":"1","format":"xl-single","id":"","xl":["3","9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
        r#"[["9fda9dc5-898a-4bc9-af3d-72f3128280b5"]],"SIPMOD"]}"#,
    );
    assert!(corrupted(decode(inner.as_bytes())));
}

#[test]
fn another_identity_spelling_is_refused() {
    for spelled in [
        "9FDA9DC5-898A-4BC9-AF3D-72F3128280B5",
        "9fda9dc5898a4bc9af3d72f3128280b5",
        "{9fda9dc5-898a-4bc9-af3d-72f3128280b5}",
        "urn:uuid:9fda9dc5-898a-4bc9-af3d-72f3128280b5",
        "9fda9dc5-898a-4bc9-af3d-72f3128280b",
        "",
    ] {
        let this = format!("\"this\":\"{spelled}\"");
        assert!(
            corrupted(altered("\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\"", &this)),
            "{spelled}"
        );
    }
    assert!(corrupted(altered("\"f182e48f-447a-42a0-b661-c6d579248e7c\"", "\"x\"")));
    assert!(corrupted(altered(
        "ec71db4e-b81d-4b28-b8b6-3882b0ba8a88",
        "EC71DB4E-B81D-4B28-B8B6-3882B0BA8A88"
    )));
}

#[test]
fn values_outside_the_specification_are_refused() {
    assert!(corrupted(altered("\"format\":\"xl\"", "\"format\":\"fs\"")));
    assert!(corrupted(altered("\"format\":\"xl\"", "\"format\":\"xl-single\"")));
    assert!(corrupted(altered("SIPMOD+PARITY", "sipmod+parity")));
    assert!(corrupted(altered("SIPMOD+PARITY", "XXHASH")));
    assert!(corrupted(altered("\"version\":\"1\"", "\"version\":1")));
    assert!(corrupted(altered(",\"f182e48f-447a-42a0-b661-c6d579248e7c\"", "")));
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

#[test]
fn stored_sets_that_break_the_set_rules_are_refused() {
    let ids: Vec<String> = (10..=26)
        .map(|number| format!("\"9fda9dc5-898a-4bc9-af3d-72f3128280{number}\""))
        .collect();
    let seventeen = format!("[[{}]]", ids.join(","));
    let uneven = format!("[[{},{}],[{}]]", ids[0], ids[1], ids[2]);
    let lone_twice = format!("[[{}],[{}]]", ids[0], ids[1]);
    let stored = concat!(
        r#"[["9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
        r#""f182e48f-447a-42a0-b661-c6d579248e7c"]]"#,
    );
    for sets in ["[]", "[[]]", &seventeen, &uneven, &lone_twice] {
        assert_eq!(
            altered(stored, sets),
            Err(LayoutError::CorruptedFormat("sets")),
            "{sets}"
        );
    }
}
