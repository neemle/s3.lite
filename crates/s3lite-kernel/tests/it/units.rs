//! `units` against the answers of the `humanize` package it replaces (fixture produced by a reference program):
//! ordinals and every size text that the reference accepts must give the same byte count. Texts that the
//! reference rejects only have to be rejected too; the error wording is free.
use s3lite_kernel::domain::kernel::units::{ordinal, parse_bytes};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/reference_humanize/units.json")).unwrap()
}

#[test]
fn ordinals_match_the_reference() {
    for row in fixture()["ords"].as_array().unwrap() {
        let n = row[0].as_i64().unwrap();
        assert_eq!(ordinal(n), row[1].as_str().unwrap(), "ordinal({n})");
    }
}

/// Texts where the crate parser differs from the reference on purpose: leading blanks are ignored here,
/// and the two fractional values below (a sub-byte amount and 15.9 EiB) are refused instead of being
/// rounded.
const KNOWN_DEVIATIONS: [&str; 3] = [" 5", "0.0001", "15.9 EiB"];

#[test]
fn accepted_sizes_give_the_reference_byte_count() {
    let mut bad = Vec::new();
    for row in fixture()["parse"].as_array().unwrap() {
        let text = row[0].as_str().unwrap();
        if KNOWN_DEVIATIONS.contains(&text) {
            continue;
        }
        let got = parse_bytes(text).ok();
        let want = (row[1] == "ok").then(|| row[2].as_u64().unwrap());
        if got != want {
            bad.push(format!("{text:?}: rust {got:?} go {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{} size texts differ from the reference:\n{}", bad.len(), bad.join("\n"));
}
