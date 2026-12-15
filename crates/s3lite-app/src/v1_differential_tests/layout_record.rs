//! The drive format record: how the server reads and writes `format.json` against `LayoutFormat`.

use s3lite_erasure::cmd::{FormatErasureV3, check_format_erasure_value};
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_v1_layout::V1Layout;

const RECORD: &str = concat!(
    r#"{"version":"1","format":"xl","id":"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88","#,
    r#""xl":{"version":"3","this":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","#,
    r#""sets":[["9fda9dc5-898a-4bc9-af3d-72f3128280b5","f182e48f-447a-42a0-b661-c6d579248e7c"]],"#,
    r#""distributionAlgo":"SIPMOD+PARITY"}}"#,
);
const DEPLOYMENT: &str = "ec71db4e-b81d-4b28-b8b6-3882b0ba8a88";

/// The server's reading of one record: decoded, then its versions and backend checked.
fn old_read(record: &[u8]) -> anyhow::Result<FormatErasureV3> {
    let format: FormatErasureV3 = wire_json::from_slice(record)?;
    check_format_erasure_value(&format, None)?;
    Ok(format)
}

fn altered(from: &str, to: &str) -> Vec<u8> {
    assert!(RECORD.contains(from), "{from}");
    RECORD.replacen(from, to, 1).into_bytes()
}

/// Whether the server and the crate accept the record.
fn accepted(record: &[u8]) -> (bool, bool) {
    let new_read = V1Layout::default().decode_format(record);
    (old_read(record).is_ok(), new_read.is_ok())
}

#[test]
fn both_readers_take_and_refuse_the_same_ordinary_records() {
    let cases = [
        (RECORD.as_bytes().to_vec(), true),
        (altered("\"distributionAlgo\":\"SIPMOD+PARITY\"", "\"extra\":1"), true),
        (altered("\"format\":\"xl\"", "\"format\":\"fs\""), false),
        (altered("\"version\":\"1\",", ""), false),
        (altered("\"version\":\"1\",", "\"version\":\"1\",\"version\":\"1\","), false),
        (altered("\"version\":\"3\"", "\"version\":\"2\""), false),
        (altered(&format!("\"{DEPLOYMENT}\""), "null"), false),
        (RECORD.as_bytes()[..RECORD.len() - 1].to_vec(), false),
        (Vec::new(), false),
    ];
    for (record, expected) in cases {
        let text = String::from_utf8_lossy(&record).into_owned();
        assert_eq!(accepted(&record), (expected, expected), "{text}");
    }
}

#[test]
fn difference_the_crate_refuses_records_the_server_reads() {
    let listed = concat!(r#"{"version":"1","format":"xl-single","id":"","#, r#""xl":["3","a",[["a"]],"SIPMOD"]}"#);
    let cases = [
        altered(DEPLOYMENT, "not-a-uuid"),
        altered("SIPMOD+PARITY", "XXHASH"),
        listed.as_bytes().to_vec(),
    ];
    for record in cases {
        let text = String::from_utf8_lossy(&record).into_owned();
        assert_eq!(accepted(&record), (true, false), "{text}");
    }
}

#[test]
fn difference_the_crate_reads_records_the_server_refuses() {
    for unknown in ["1e400", "\"\\ud800\""] {
        let record = altered("{\"version\"", &format!("{{\"extra\":{unknown},\"version\""));
        assert_eq!(accepted(&record), (false, true), "{unknown}");
    }
}

/// What each writer makes of a record both read.
fn rewritten(record: &[u8]) -> (String, String) {
    let layout = V1Layout::default();
    let old = wire_json::to_vec(&old_read(record).unwrap()).unwrap();
    let new = layout.encode_format(&layout.decode_format(record).unwrap()).unwrap();
    (String::from_utf8(old).unwrap(), String::from_utf8(new).unwrap())
}

#[test]
fn both_writers_give_the_same_bytes_for_a_record_of_plain_identities() {
    let (old, new) = rewritten(RECORD.as_bytes());
    assert_eq!(old, new);
    assert_eq!(new, RECORD);
}

#[test]
fn difference_the_writers_escape_identities_differently() {
    let marked = altered("\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\"", "\"this\":\"<&>\"");
    let (old, new) = rewritten(&marked);
    assert!(old.contains("\\u003c\\u0026\\u003e"), "{old}");
    assert!(new.contains("<&>"), "{new}");
}

#[test]
fn difference_a_damaged_record_is_reported_in_other_words() {
    let cut = &RECORD.as_bytes()[..RECORD.len() - 1];
    let old = old_read(cut).unwrap_err().to_string();
    let new = V1Layout::default().decode_format(cut).unwrap_err().to_string();
    assert_eq!(old, "unexpected end of JSON input");
    assert_eq!(new, "corrupted format: not a format record");
}
