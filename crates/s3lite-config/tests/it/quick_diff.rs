//! `pkg::quick` against the real pkg/quick (DOS-83). tests/fixtures/go_quick/cases.json was produced once by a Go program
//! (the oracle is not kept in the tree): LoadConfig on valid, malformed and mistyped
//! JSON (the error texts, including the highlighted line of FormatJSONSyntaxError) and the values CheckData rejects.
//!
//! Known, documented difference (not asserted): a document that starts with a byte order mark (Go reports the syntax error at a
//! different byte offset). Field names are matched case insensitively, a JSON array is no struct, and the Go type named in a
//! type error (`int`, `main.Cfg`, `[]string`, `map[string]string`) are asserted.
use crate::{BadVer, Cfg, NoVer};
use s3lite_config::pkg::quick;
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

fn nullish(v: &serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Array(a) if a.is_empty() => serde_json::Value::Null,
        serde_json::Value::Object(o) if o.is_empty() => serde_json::Value::Null,
        serde_json::Value::Object(o) => serde_json::Value::Object(o.iter().map(|(k, v)| (k.clone(), nullish(v))).collect()),
        // Go prints 0 where serde prints 0.0 and the fixture parses them back as integers: compare numbers as floats
        serde_json::Value::Number(n) => serde_json::Number::from_f64(n.as_f64().unwrap_or(0.0)).map_or(serde_json::Value::Null, serde_json::Value::Number),
        other => other.clone(),
    }
}

#[test]
fn load_config_matches_go() {
    let fx = fixture();
    let directory = tempfile_dir("load");
    let mut bad: Vec<String> = Vec::new();
    for (i, c) in fx["load"].as_array().unwrap().iter().enumerate() {
        let input = c["input"].as_str().unwrap();
        if input == "<missing file>" || known_gap(input) {
            continue;
        }
        let path = directory.join(format!("load{:03}.json", i));
        std::fs::write(&path, input.as_bytes()).unwrap();
        let p = path.to_str().unwrap();
        let mut config = Cfg::default();
        let r = quick::load_config(p, &NoEtcd::None, &mut config);
        let want_ok = c["ok"].as_bool().unwrap();
        match (&r, want_ok) {
            (Ok(_), true) => {
                let got = nullish(&serde_json::to_value(&config).unwrap());
                let want = nullish(&serde_json::from_str::<serde_json::Value>(c["remarshal"].as_str().unwrap()).unwrap());
                if got != want {
                    bad.push(format!("{:?}: remarshal rust {} go {}", input, got, want));
                }
            }
            (Err(e), false) => {
                let (g, w) = (e.to_string(), c["err"].as_str().unwrap().to_string());
                if g != w {
                    bad.push(format!("{:?}: error\n   rust {:?}\n   go   {:?}", input, g, w));
                }
            }
            _ => bad.push(format!("{:?}: ok rust {} go {} ({:?})", input, r.is_ok(), want_ok, r.err().map(|e| e.to_string()))),
        }
    }
    let shown: Vec<_> = bad.iter().take(20).cloned().collect();
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), shown.join("\n"));
}

#[test]
fn missing_file_is_not_exist() {
    let mut config = Cfg::default();
    let e = quick::load_config("/nonexistent-dir-zz/c.json", &NoEtcd::None, &mut config).unwrap_err();
    assert!(s3lite_kernel::pkg::os::is_not_exist(&e));
    assert_eq!(e.to_string(), "open /nonexistent-dir-zz/c.json: no such file or directory");
}

#[test]
fn check_data_rejections_match_go() {
    let fx = fixture();
    let save = fx["save"].as_array().unwrap();
    let want = |n: &str| save.iter().find(|c| c["name"] == format!("check_{}", n)).unwrap()["err"].as_str().unwrap().to_string();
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
    let d = std::env::temp_dir().join(format!("quick_diff_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
