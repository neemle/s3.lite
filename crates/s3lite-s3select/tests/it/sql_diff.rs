//! S3 Select SQL parser parity (DOS-83): the REAL Go `sql.ParseSelectStatement` (participle v0.7.1 grammar plus analysis)
//! was run over 2791 valid, malformed and mutated queries by `scripts/gen_go_sqlparse.sh`
//! (tests/fixtures/go_sqlparse/gen/main.go -> cases.json). The Rust port must reach the same verdict, the same S3 error
//! code and the same error message for every one of them.
use s3lite_s3select::internal::s3select::sql;

const FIXTURE: &str = include_str!("../fixtures/go_sqlparse/cases.json");

fn verdict(q: &str) -> (bool, String, String) {
    match sql::parse_select_statement(q) {
        Ok(_) => (true, String::new(), String::new()),
        Err(e) => match s3lite_errkit::find::<_, sql::S3Error>(&e) {
            Some(s) => (false, s.error_code(), s.error_message()),
            None => (false, "?".to_string(), e.to_string()),
        },
    }
}

#[test]
fn parse_select_statement_matches_go() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() > 2000);
    let mut bad = Vec::new();
    for c in &cases {
        let q = c["q"].as_str().unwrap();
        let want_ok = c["ok"].as_bool().unwrap();
        let want_code = c["code"].as_str().unwrap_or("");
        let want_msg = c["msg"].as_str().unwrap_or("");
        let (ok, code, message) = verdict(q);
        if ok != want_ok || code != want_code || message != want_msg {
            bad.push(format!("{q:?}\n   go   : ok={want_ok} {want_code} {want_msg}\n   rust : ok={ok} {code} {message}"));
        }
    }
    let shown: Vec<_> = bad.iter().take(25).cloned().collect();
    assert!(bad.is_empty(), "{} of {} queries differ from Go:\n{}", bad.len(), cases.len(), shown.join("\n"));
}
