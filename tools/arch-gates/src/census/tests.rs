use super::*;
use serde_json::json;
use std::path::PathBuf;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn state_and_constant_tables() {
    assert!(is_state("globalX", "Lazy<Foo>"));
    assert!(is_state("x", "AtomicBool"));
    assert!(!is_state("RE", "Lazy<Regex>"));
    assert!(!is_state("T", "LazyLock<MetricDescriptor>"));
    assert!(!is_state("c", "Lazy<Vec<String>>"));
}

fn counts(list: &[(&str, u64)]) -> Counts {
    list.iter().map(|(file, count)| (file.to_string(), *count)).collect()
}

fn baseline(statics: &[(&str, u64)], uses: &[(&str, u64)], refs: &[(&str, u64)]) -> Value {
    let block = |list: &[(&str, u64)]| json!({"total": total(&counts(list)), "by_crate": {}, "by_file": counts(list)});
    json!({"statics": block(statics), "global_uses": block(uses), "refs": block(refs)})
}

fn current(statics: &[(&str, u64)], uses: &[(&str, u64)], refs: &[(&str, u64)]) -> [(&'static str, Counts); 3] {
    [("statics", counts(statics)), ("global_uses", counts(uses)), ("refs", counts(refs))]
}

#[test]
fn equal_and_lower_pass() {
    let base = baseline(&[("a.rs", 2)], &[("a.rs", 5)], &[("a.rs", 7)]);
    let now = current(&[("a.rs", 1)], &[("a.rs", 5)], &[("a.rs", 6)]);
    assert_eq!(compare(&base, &now, true), Ok(vec![]));
}

#[test]
fn a_new_static_in_a_new_file_fails() {
    let base = baseline(&[("a.rs", 1)], &[], &[("a.rs", 1)]);
    let now = current(&[("a.rs", 1), ("b.rs", 1)], &[], &[("a.rs", 1), ("b.rs", 1)]);
    let got = compare(&base, &now, true).unwrap();
    assert!(got.iter().any(|message| message.contains("b.rs")), "{got:?}");
}

#[test]
fn growth_of_a_total_fails() {
    let base = baseline(&[], &[("a.rs", 1)], &[("a.rs", 1)]);
    let now = current(&[], &[("a.rs", 2)], &[("a.rs", 2)]);
    assert!(!compare(&base, &now, false).unwrap().is_empty());
}

#[test]
fn a_baseline_that_cannot_be_judged_is_an_error() {
    let now = current(&[("a.rs", 1)], &[], &[]);
    assert!(compare(&json!({}), &now, true).is_err());
    let mut base = baseline(&[("a.rs", 1)], &[], &[]);
    base["statics"]["by_file"]["a.rs"] = json!("9");
    assert!(compare(&base, &now, true).is_err());
}

fn state(file: &str, name: &str) -> State {
    State { file: file.into(), name: name.into(), ty: "AtomicBool".into(), span: (0, 1) }
}

#[test]
fn allowed_statics_are_split_off_and_stale_entries_found() {
    let allow = Allow::from([(("a.rs".into(), "X".into()), "why".into()), (("c.rs".into(), "Z".into()), "gone".into())]);
    let (counted, allowed, stale) = split_allowed(vec![state("a.rs", "X"), state("b.rs", "Y")], &allow);
    assert_eq!(counted.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["Y"]);
    assert_eq!(allowed.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["X"]);
    assert_eq!(stale, [("c.rs".to_string(), "Z".to_string())]);
}

#[test]
fn an_allowed_name_is_no_use_in_its_own_file() {
    let file = "crates/k/src/env.rs";
    let code = "static globalRootCAs: RwLock<u8> = x; fn f() { globalRootCAs.read(); }";
    let sources = Sources::from([(file.to_string(), code.to_string())]);
    let allowed = [state(file, "globalRootCAs")];
    let (uses, _, _) = count_uses(&sources, &[], &allowed, &BTreeSet::new());
    assert_eq!(total(&uses), 0);
}

#[test]
fn references_and_accessor_calls_are_counted() {
    let code = "fn app() {} fn f() { app(); globalX.go(); Y.go(); }";
    let sources = Sources::from([("crates/k/src/a.rs".to_string(), code.to_string())]);
    let statics = [state("crates/o/src/b.rs", "globalX"), state("crates/o/src/b.rs", "Y")];
    let (uses, accessor, per_name) = count_uses(&sources, &statics, &[], &BTreeSet::new());
    // a static of another crate counts by its global name only; the declaration of `app` is no call
    assert_eq!((total(&uses), total(&accessor)), (1, 1));
    assert_eq!(per_name.get("globalX"), Some(&1));
}

#[test]
fn the_checked_in_allow_list_is_complete() {
    let allow = load_allow(&repo()).unwrap();
    assert!(!allow.is_empty() && allow.values().all(|reason| !reason.trim().is_empty()), "every entry has a reason");
    let (_, statics) = collect(&repo()).unwrap();
    assert!(split_allowed(statics, &allow).2.is_empty(), "no stale entry");
}

#[test]
fn the_repository_is_within_the_baseline() {
    assert_eq!(cli::run(&repo(), &["--check".to_string()]), Ok(0));
}
