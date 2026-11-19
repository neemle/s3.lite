//! `pkg::quick` against the real pkg/quick (DOS-83). tests/fixtures/go_quick/cases.json was produced once by a Go program
//! (the oracle is not kept in the tree): LoadConfig / GetVersion on valid, malformed and mistyped
//! JSON (the error texts, including the highlighted line of FormatJSONSyntaxError), SaveConfig on structs (tab indented
//! bytes, HTML escaping, the `.old` backup, 0600 files in 0700 directories) and the values CheckData rejects.
//!
//! Known, documented difference (not asserted): a document that starts with a byte order mark (Go reports the syntax error at a
//! different byte offset). Field names are matched case insensitively, a JSON array is no struct, and the Go type named in a
//! type error (`int`, `main.Cfg`, `[]string`, `map[string]string`, `struct { Version string }`) are asserted.
use crate::{BadVer, Cfg, Inner, NoVer};
use s3lite_config::pkg::quick;
use std::collections::BTreeMap;
use std::sync::Arc;

const FIXTURE: &str = include_str!("../fixtures/go_quick/cases.json");

type NoEtcd = Option<Arc<dyn s3lite_config::pkg::quick::ConfigStore>>;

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
        serde_json::Value::Object(object) => serde_json::Value::Object(object.iter().map(|(k, value)| (k.clone(), nullish(value))).collect()),
        // Go prints 0 where serde prints 0.0 and the fixture parses them back as integers: compare numbers as floats
        serde_json::Value::Number(n) => serde_json::Number::from_f64(n.as_f64().unwrap_or(0.0)).map_or(serde_json::Value::Null, serde_json::Value::Number),
        other => other.clone(),
    }
}

/// The loaded config, marshalled again, is what Go printed (a document that must load).
fn compare_remarshal(input: &str, case: &serde_json::Value, config: &Cfg, bad: &mut Vec<String>) {
    let got = nullish(&serde_json::to_value(config).unwrap());
    let want = nullish(&serde_json::from_str::<serde_json::Value>(case["remarshal"].as_str().unwrap()).unwrap());
    if got != want {
        bad.push(format!("{:?}: remarshal rust {} go {}", input, got, want));
    }
}

/// The error text of a document that must not load is the text Go printed.
fn compare_error_text(input: &str, case: &serde_json::Value, error: &impl std::fmt::Display, bad: &mut Vec<String>) {
    let (rust_error, w) = (error.to_string(), case["err"].as_str().unwrap().to_string());
    if rust_error != w {
        bad.push(format!("{:?}: error\n   rust {:?}\n   go   {:?}", input, rust_error, w));
    }
}

fn compare_loaded_config<T, E: std::fmt::Display>(input: &str, case: &serde_json::Value, config: &Cfg, test_config: Result<T, E>, bad: &mut Vec<String>) {
    let want_ok = case["ok"].as_bool().unwrap();
    match (&test_config, want_ok) {
        (Ok(_), true) => compare_remarshal(input, case, config, bad),
        (Err(error), false) => compare_error_text(input, case, error, bad),
        _ => bad.push(format!("{:?}: ok rust {} go {} ({:?})", input, test_config.is_ok(), want_ok, test_config.err().map(|error| error.to_string()))),
    }
}

fn compare_loaded_version(input: &str, case: &serde_json::Value, test_path: &str, bad: &mut Vec<String>) {
    let version_result = quick::get_version(test_path, &NoEtcd::None);
    let want_v = case["version"].as_str().unwrap_or("");
    let want_verr = case["versionErr"].as_str().unwrap_or("");
    match version_result {
        Ok(version_result) if want_verr.is_empty() && version_result == want_v => {}
        Err(error) if !want_verr.is_empty() && error.to_string() == want_verr => {}
        other => bad.push(format!("{:?}: GetVersion rust {:?} go ({:?}, err {:?})", input, other.map_err(|error| error.to_string()), want_v, want_verr)),
    }
}

fn check_load_case(directory: &std::path::Path, i: usize, case: &serde_json::Value, bad: &mut Vec<String>) {
    let input = case["input"].as_str().unwrap();
    if input == "<missing file>" || known_gap(input) {
        return;
    }
    let path = directory.join(format!("load{:03}.json", i));
    std::fs::write(&path, input.as_bytes()).unwrap();
    let test_path = path.to_str().unwrap();
    let mut config = Cfg::default();
    let test_config = quick::load_config(test_path, &NoEtcd::None, &mut config);
    compare_loaded_config(input, case, &config, test_config, bad);
    compare_loaded_version(input, case, test_path, bad);
}

#[test]
fn load_config_matches_go() {
    let fx = fixture();
    let directory = tempfile_dir("load");
    let mut bad: Vec<String> = Vec::new();
    for (i, case) in fx["load"].as_array().unwrap().iter().enumerate() {
        check_load_case(&directory, i, case, &mut bad);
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

fn build_first_saved_config() -> Cfg {
    Cfg {
        version: "33".into(),
        name: "<first>&".into(),
        count: 1,
        ratio: 2.5,
        on: true,
        tags: Some(vec!["a".into(), "b".into()]),
        inner: Inner { count: 3, tags: Some(vec!["x".into()]) },
        entries: Some([("z".to_string(), "1".to_string()), ("a".to_string(), "2".to_string())].into_iter().collect()),
    }
}

fn assert_saved_file_modes(test_directory: &std::path::Path, ps: &str, first: &serde_json::Value, second: &serde_json::Value) {
    use std::os::unix::fs::PermissionsExt;
    let mode = |test_path: &std::path::Path| format!("{:04o}", std::fs::metadata(test_path).unwrap().permissions().mode() & 0o777);
    assert_eq!(mode(test_directory), first["fileMode"].as_str().unwrap());
    assert_eq!(mode(test_directory.parent().unwrap()), first["dirMode"].as_str().unwrap());
    assert_eq!(mode(std::path::Path::new(&format!("{}.old", ps))), second["dirMode"].as_str().unwrap());
}

#[test]
fn save_config_matches_go() {
    let fx = fixture();
    let save = fx["save"].as_array().unwrap();
    let by = |n: &str| save.iter().find(|case| case["name"] == n).unwrap().clone();
    let directory = tempfile_dir("save");
    let test_directory = directory.join("sub").join("deep").join("config.json");
    let ps = test_directory.to_str().unwrap();
    let c1 = build_first_saved_config();
    quick::save_config(&c1, ps, &NoEtcd::None).unwrap();
    let first = by("first");
    assert_eq!(std::fs::read_to_string(&test_directory).unwrap(), first["file"].as_str().unwrap());
    let c2 = Cfg { version: "34".into(), name: "second".into(), ..Default::default() };
    quick::save_config(&c2, ps, &NoEtcd::None).unwrap();
    let second = by("second");
    assert_eq!(std::fs::read_to_string(&test_directory).unwrap(), second["file"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(format!("{}.old", ps)).unwrap(), second["old"].as_str().unwrap());
    assert_saved_file_modes(&test_directory, ps, &first, &second);
    let config = quick::new(&c1).unwrap();
    assert_eq!(config.string(), by("string")["file"].as_str().unwrap());
}

#[test]
fn check_data_rejections_match_go() {
    let fx = fixture();
    let save = fx["save"].as_array().unwrap();
    let want = |n: &str| save.iter().find(|case| case["name"] == format!("check_{}", n)).unwrap()["err"].as_str().unwrap().to_string();
    let directory = tempfile_dir("check");
    let f = |n: &str| directory.join(format!("{}.json", n)).to_str().unwrap().to_string();
    let error_text = |result: anyhow::Result<()>| result.unwrap_err().to_string();
    let map: BTreeMap<String, String> = [("version".to_string(), "1".to_string())].into_iter().collect();
    // a map serializes to a JSON object with a version key: Go rejects it because it is not a struct, the port cannot tell
    assert!(quick::save_config(&map, &f("map"), &NoEtcd::None).is_ok());
    assert_eq!(error_text(quick::save_config("x", &f("string"), &NoEtcd::None)), want("string"));
    assert_eq!(error_text(quick::save_config(&5, &f("int"), &NoEtcd::None)), want("int"));
    assert_eq!(error_text(quick::save_config(&NoVer::default(), &f("nover"), &NoEtcd::None)), want("nover"));
    assert_eq!(error_text(quick::save_config(&BadVer { version: 3 }, &f("badver"), &NoEtcd::None)), want("badver"));
}

#[test]
fn format_json_syntax_error_is_go_exact() {
    // quick.FormatJSONSyntaxError with the default width (25) when the terminal width is unknown
    assert_eq!(quick::format_json_syntax_error(b"{\"a\":1,}", 8), "    1: {\"a\":1,}  <<<<");
    assert_eq!(quick::format_json_syntax_error(b"a\n\tb\n", 4), "    2:  \tb  <<<<");
}

fn tempfile_dir(tag: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!("quick_diff_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&test_temp_dir);
    std::fs::create_dir_all(&test_temp_dir).unwrap();
    test_temp_dir
}
