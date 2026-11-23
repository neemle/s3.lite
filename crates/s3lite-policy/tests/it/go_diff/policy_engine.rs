use s3lite_policy::domain::policy as pol;
use serde_json::Value;
use s3lite_policy::domain::policy::condition;
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use crate::go_diff::args_canon::{fixture, string_field};
use crate::go_diff::op_static::run_case;

#[test]
fn policy_engine_matches_go() {
    let cases = fixture("cases.jsonl");
    let expected = fixture("expected.jsonl");
    std::panic::set_hook(Box::new(|_| {}));
    let mut fails: Vec<String> = Vec::new();
    let mut total = 0usize;
    for (n, (value, w)) in cases.lines().zip(expected.lines()).enumerate() {
        total += 1;
        let (value, w): (Value, Value) = (serde_json::from_str(value).unwrap(), serde_json::from_str(w).unwrap());
        let test_catch_unwind = catch_unwind(AssertUnwindSafe(|| run_case(&value, &w))).unwrap_or_else(|_| Err("rust panicked".to_string()));
        if let Err(error) = test_catch_unwind {
            let input = string_field(&value, "policy");
            fails.push(format!("case {} ({}): {}\n    input: {}", n + 1, string_field(&value, "op"), error, input.chars().take(300).collect::<String>()));
        }
    }
    let _ = std::panic::take_hook();
    assert_eq!(cases.lines().count(), expected.lines().count(), "cases and expected differ in length");
    if let Some(path) = std::env::var("POLICY_DIFF_REPORT").ok().filter(|item| !item.is_empty()) {
        std::fs::write(path, fails.join("\n")).unwrap();
    }
    let show: usize = std::env::var("POLICY_DIFF_SHOW").ok().and_then(|other_value| other_value.parse().ok()).unwrap_or(25);
    for f in fails.iter().take(show) {
        eprintln!("{}", f);
    }
    assert!(fails.is_empty(), "{} of {} cases differ from the Go engine", fails.len(), total);
}
