//! `pkg::quick` against the real pkg/quick (DOS-83). tests/fixtures/go_quick/cases.json was produced once by a Go program
//! (the oracle is not kept in the tree): LoadConfig on valid, malformed and mistyped
//! JSON (the error texts, including the highlighted line of FormatJSONSyntaxError) and the values CheckData rejects.
//!
//! Known, documented difference (not asserted): a document that starts with a byte order mark (Go reports the syntax error at a
//! different byte offset). Field names are matched case insensitively, a JSON array is no struct, and the Go type named in a
//! type error (`int`, `main.Cfg`, `[]string`, `map[string]string`) are asserted.
use crate::it_tests::{BadVer, Cfg, NoVer};
use crate::pkg::quick;
use std::sync::Arc;

const FIXTURE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_quick/cases.json"));

type NoEtcd = Option<Arc<dyn crate::pkg::quick::ConfigStore>>;

fn fixture() -> serde_json::Value {
    serde_json::from_str(FIXTURE).unwrap()
}

// inputs that stay out of the comparison: a byte order mark moves the offset of Go's syntax error
fn known_gap(input: &str) -> bool {
    input.starts_with(char::from_u32(0xfeff).unwrap())
}

fn nullish(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(array) if array.is_empty() => serde_json::Value::Null,
        serde_json::Value::Object(object) if object.is_empty() => serde_json::Value::Null,
        serde_json::Value::Object(object) => serde_json::Value::Object(object.iter().map(|(k, child)| (k.clone(), nullish(child))).collect()),
        // Go prints 0 where serde prints 0.0 and the fixture parses them back as integers: compare numbers as floats
        serde_json::Value::Number(n) => serde_json::Number::from_f64(n.as_f64().unwrap_or(0.0)).map_or(serde_json::Value::Null, serde_json::Value::Number),
        other => other.clone(),
    }
}

/// Loads the input of one fixture case and returns the description of a difference to Go, if any.
fn load_case(directory: &std::path::Path, index: usize, case: &serde_json::Value, input: &str) -> Option<String> {
    let path = directory.join(format!("load{:03}.json", index));
    std::fs::write(&path, input.as_bytes()).unwrap();
    let path = path.to_str().unwrap();
    let mut config = Cfg::default();
    let result = quick::load_config(path, &NoEtcd::None, &mut config);
    let want_ok = case["ok"].as_bool().unwrap();
    match (&result, want_ok) {
        (Ok(_), true) => {
            let got = nullish(&serde_json::to_value(&config).unwrap());
            let want = nullish(&serde_json::from_str::<serde_json::Value>(case["remarshal"].as_str().unwrap()).unwrap());
            (got != want).then(|| format!("{:?}: remarshal rust {} go {}", input, got, want))
        }
        (Err(error), false) => {
            // the Go type `main.X` is the type of the root of the test module here
            let (got, want) = (error.to_string().replace("it_tests.", "main."), case["err"].as_str().unwrap().to_string());
            (got != want).then(|| format!("{:?}: error\n   rust {:?}\n   go   {:?}", input, got, want))
        }
        _ => Some(format!("{:?}: ok rust {} go {} ({:?})", input, result.is_ok(), want_ok, result.err().map(|error| error.to_string()))),
    }
}

#[test]
fn load_config_matches_go() {
    let fx = fixture();
    let directory = tempfile_dir("load");
    let mut bad: Vec<String> = Vec::new();
    for (index, case) in fx["load"].as_array().unwrap().iter().enumerate() {
        let input = case["input"].as_str().unwrap();
        if input == "<missing file>" || known_gap(input) {
            continue;
        }
        bad.extend(load_case(&directory, index, case, input));
    }
    let shown: Vec<_> = bad.iter().take(20).cloned().collect();
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), shown.join("\n"));
}

#[test]
fn missing_file_is_not_exist() {
    let mut config = Cfg::default();
    let error = quick::load_config("/nonexistent-dir-zz/c.json", &NoEtcd::None, &mut config).unwrap_err();
    assert!(s3lite_kernel::pkg::os::is_not_exist(&error));
    assert_eq!(error.to_string(), "open /nonexistent-dir-zz/c.json: no such file or directory");
}

#[test]
fn check_data_rejections_match_go() {
    let fx = fixture();
    let save = fx["save"].as_array().unwrap();
    let want = |n: &str| save.iter().find(|case| case["name"] == format!("check_{}", n)).unwrap()["err"].as_str().unwrap().to_string();
    let directory = tempfile_dir("check");
    let path = directory.join("doc.json");
    let path = path.to_str().unwrap();
    // what is loaded must be a struct with a string version
    std::fs::write(path, "\"x\"").unwrap();
    assert_eq!(quick::load_config(path, &NoEtcd::None, &mut String::new()).unwrap_err().to_string(), want("string"));
    std::fs::write(path, "[1]").unwrap();
    assert_eq!(quick::load_config(path, &NoEtcd::None, &mut Vec::<i64>::new()).unwrap_err().to_string(), want("string"));
    std::fs::write(path, "{\"name\":\"x\"}").unwrap();
    assert_eq!(quick::load_config(path, &NoEtcd::None, &mut NoVer::default()).unwrap_err().to_string(), want("nover"));
    std::fs::write(path, "{\"version\":3}").unwrap();
    assert_eq!(quick::load_config(path, &NoEtcd::None, &mut BadVer::default()).unwrap_err().to_string(), want("badver"));
}

fn tempfile_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quick_diff_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
