//! The drive format record: how the server reads and writes `format.json` against `LayoutFormat`.

use s3lite_erasure::cmd::{FormatErasureV3, check_format_erasure_value};
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;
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

/// A deployment id that is no UUID, a distribution nothing names and an array in place of `xl` are read by the server,
/// which stops at start on the first only; the crate reads them as well. A record that is itself an array, or an `xl`
/// array with an element too many, is refused by both.
#[test]
fn both_read_a_record_with_a_loose_id_distribution_or_pool() {
    let pool = |members: &str| format!(r#"{{"version":"1","format":"xl-single","id":"","xl":{members}}}"#);
    let read = [
        altered(DEPLOYMENT, "not-a-uuid"),
        altered("SIPMOD+PARITY", "XXHASH"),
        pool(r#"["3","a",[["a"]],"SIPMOD"]"#).into_bytes(),
    ];
    let refused = [
        pool(r#"["3","a",[["a"]],"SIPMOD","more"]"#).into_bytes(),
        br#"["1","xl","",["3","a",[],"SIPMOD"]]"#.to_vec(),
    ];
    for (records, expected) in [(read.to_vec(), true), (refused.to_vec(), false)] {
        for record in records {
            let text = String::from_utf8_lossy(&record).into_owned();
            assert_eq!(accepted(&record), (expected, expected), "{text}");
        }
    }
}

#[test]
fn both_refuse_an_unknown_member_no_value_can_hold() {
    for unknown in ["1e400", "\"\\ud800\""] {
        let record = altered("{\"version\"", &format!("{{\"extra\":{unknown},\"version\""));
        assert_eq!(accepted(&record), (false, false), "{unknown}");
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
fn both_writers_escape_identities_alike() {
    let marked = altered("\"this\":\"9fda9dc5-898a-4bc9-af3d-72f3128280b5\"", "\"this\":\"<&>\"");
    let (old, new) = rewritten(&marked);
    assert!(new.contains("\\u003c\\u0026\\u003e"), "{new}");
    assert_eq!(new, old);
}

/// Both refuse a cut record. The server words it as the end of the input; the crate can only say it is no record (its
/// error type holds no text), so an adapter has to carry the server's words.
#[test]
fn a_cut_record_is_refused_by_both_and_the_server_words_it_as_the_end_of_the_input() {
    let cut = &RECORD.as_bytes()[..RECORD.len() - 1];
    assert_eq!(old_read(cut).unwrap_err().to_string(), "unexpected end of JSON input");
    let new = V1Layout::default().decode_format(cut);
    assert_eq!(new, Err(LayoutError::CorruptedFormat("not a format record")));
}

/// The record cut at every length and with one bit changed in every byte, with where it was damaged.
fn damaged() -> impl Iterator<Item = (String, Vec<u8>)> {
    let record = RECORD.as_bytes();
    let cut = (0..record.len()).map(|length| (format!("cut at {length}"), record[..length].to_vec()));
    let flipped = (0..record.len()).map(|at| {
        let mut changed = record.to_vec();
        changed[at] ^= 1;
        (format!("bit changed at {at}"), changed)
    });
    cut.chain(flipped)
}

#[test]
fn both_judge_a_damaged_record_alike() {
    let differing = |(case, bytes): (String, Vec<u8>)| {
        let (old, new) = accepted(&bytes);
        (old != new).then(|| format!("{case}: server {old}, crate {new}"))
    };
    let found: Vec<_> = damaged().filter_map(differing).collect();
    let shown: Vec<_> = found.iter().take(20).collect();
    assert!(found.is_empty(), "{} damaged records judged differently: {shown:?}", found.len());
}
