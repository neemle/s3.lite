//! S3 Select request decoding against the real Go `NewS3Select` (DOS-83). tests/fixtures/go_s3select_req/cases.json is
//! produced by scripts/gen_go_s3select_req.sh (tests/fixtures/go_s3select_req/gen/main.go): the error code and message (or
//! plain decoder error) Go gives for 280 request bodies: repeated elements, number and entity errors, comments / CDATA /
//! directives, declarations, name spaces, attributes, bytes the decoder refuses. The Rust decoder (the encoding/xml token
//! stream of internal::s3select::xmldecode) must give the same code and text for every one of them.
use s3lite_s3select::internal::s3select::{as_select_error, new_s3_select};
use std::io::Cursor;

const FIXTURE: &str = include_str!("../fixtures/go_s3select_req/cases.json");

fn verdict(xml: &str) -> (bool, String, String) {
    let mut cursor = Cursor::new(xml.as_bytes().to_vec());
    match new_s3_select(&mut cursor) {
        Ok(_) => (true, String::new(), String::new()),
        Err(error) => match as_select_error(&error) {
            Some((code, message, _)) => (false, code, message),
            None => (false, "?".to_string(), error.to_string()),
        },
    }
}

#[test]
fn new_s3_select_matches_go() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() > 250);
    let mut bad = Vec::new();
    for case in &cases {
        let xml = case["xml"].as_str().unwrap();
        let want = (case["ok"].as_bool().unwrap(), case["code"].as_str().unwrap_or("").to_string(), case["msg"].as_str().unwrap_or("").to_string());
        let got = verdict(xml);
        if got == want {
            continue;
        }
        bad.push(format!("{xml:?}\n   go   : {want:?}\n   rust : {got:?}"));
    }
    let shown: Vec<_> = bad.iter().take(20).cloned().collect();
    assert!(bad.is_empty(), "{} of {} bodies differ from Go:\n{}", bad.len(), cases.len(), shown.join("\n"));
}
