//! `pkg::quick` beyond the Go diff fixtures: encodings, file handling, YAML, etcd storage and the diff helpers.
use crate::common::scratch;
use crate::{Cfg, Inner};
use s3lite_config::pkg::quick;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

type NoEtcd = Option<Arc<dyn s3lite_config::pkg::quick::ConfigStore>>;

fn sample() -> Cfg {
    Cfg {
        version: "1".into(),
        name: "n <&> \u{2028}".into(),
        count: 3,
        ratio: 2.5,
        on: true,
        tags: Some(vec!["a".into(), "b".into()]),
        inner: Inner { a: 7, b: None },
        m: Some(BTreeMap::from([("k".to_string(), "v".to_string())])),
    }
}

// ---- encoding ----

#[test]
fn marshal_indent_matches_go_formatting() {
    let v = json!({"a": [1, 2.5, true, null, "x"], "b": {}, "c": [], "d": {"e": "q<>&"}});
    let text = String::from_utf8(quick::go_marshal_indent(&v).unwrap()).unwrap();
    let want = "{\n\t\"a\": [\n\t\t1,\n\t\t2.5,\n\t\ttrue,\n\t\tnull,\n\t\t\"x\"\n\t],\n\t\"b\": {},\n\t\"c\": [],\n\t\"d\": {\n\t\t\"e\": \"q\\u003c\\u003e\\u0026\"\n\t}\n}";
    assert_eq!(text, want);
    assert_eq!(quick::go_marshal_indent(&json!("\u{2028}\u{2029}")).unwrap(), b"\"\\u2028\\u2029\"");
}

#[test]
fn marshal_indent_formats_floats_like_go() {
    let cases = [
        (json!(0.0), "0"),
        (json!(1.0), "1"),
        (json!(1e20), "100000000000000000000"),
        (json!(1e21), "1e+21"),
        (json!(1.5e22), "1.5e+22"),
        (json!(1e-7), "1e-7"),
        (json!(-2.5e-9), "-2.5e-9"),
        (json!(0.000001), "0.000001"),
        (json!(-0.5), "-0.5"),
        (json!(i64::MIN), "-9223372036854775808"),
        (json!(u64::MAX), "18446744073709551615"),
    ];
    for (v, want) in cases {
        let got = String::from_utf8(quick::go_marshal_indent(&v).unwrap()).unwrap();
        assert_eq!(got, want, "{v}");
    }
}

#[test]
fn new_requires_a_struct_with_a_string_version() {
    let c = quick::new(&sample()).unwrap();
    assert_eq!(c.version(), "1");
    assert_eq!(c.data()["name"], "n <&> \u{2028}");
    assert!(c.string().contains("\n\t\"count\": 3"), "{}", c.string());
    assert!(format!("{c:?}").starts_with("Config {"));
    assert!(quick::new(&vec![1, 2]).unwrap_err().to_string().contains("must be struct type"));
    assert!(quick::new(&crate::NoVer::default()).unwrap_err().to_string().contains("must have field"));
    assert!(quick::new(&crate::BadVer { version: 1 }).unwrap_err().to_string().contains("must be a string"));
    assert!(quick::check_data(&json!({"version": "x"})).is_ok());
    assert!(quick::check_data(&json!({"version": 1})).is_err());
    assert!(quick::check_data(&json!(1)).is_err());
    assert_eq!(quick::Config::default().version(), "", "no data, no version");
}

#[test]
fn diff_compares_names_and_deep_diff_compares_values() {
    let a = quick::new(&sample()).unwrap();
    let mut other = sample();
    other.name = "different".into();
    let b = quick::new(&other).unwrap();
    assert!(a.diff(&b).unwrap().is_empty(), "the same fields");
    let deep = a.deep_diff(&b).unwrap();
    let names: Vec<_> = deep.iter().map(s3lite_config::pkg::quick::Field::name).collect();
    assert_eq!(names, vec!["name"]);
    assert_eq!(deep[0].value(), &json!("n <&> \u{2028}"));
    let small = quick::new(&crate::Cfg { version: "1".into(), ..Default::default() }).unwrap();
    let only_in_a = a.diff(&quick::new(&json!({"version": "1"})).unwrap()).unwrap();
    assert!(only_in_a.iter().any(|f| f.name() == "tags"));
    assert!(small.diff(&a).unwrap().is_empty());
    let empty = quick::Config::default();
    assert!(empty.diff(&a).is_err());
    assert!(a.diff(&empty).is_err());
    assert!(empty.deep_diff(&a).is_err());
    assert!(a.deep_diff(&empty).is_err());
}

// ---- files ----

#[test]
fn save_then_load_round_trips_json_and_keeps_a_backup() {
    let directory = scratch("quick_json");
    let f = directory.join("sub/dir/config.json").to_string_lossy().to_string();
    quick::save_config(&sample(), &f, &NoEtcd::None).unwrap();
    let mut back = Cfg::default();
    let c = quick::load_config(&f, &NoEtcd::None, &mut back).unwrap();
    assert_eq!(c.version(), "1");
    assert_eq!((back.name.as_str(), back.count, back.ratio, back.inner.a), ("n <&> \u{2028}", 3, 2.5, 7));
    assert_eq!(back.m.unwrap()["k"], "v");
    assert!(!std::path::Path::new(&format!("{f}.old")).exists(), "no backup for the first save");
    let mut second = sample();
    second.count = 4;
    quick::save_config(&second, &f, &NoEtcd::None).unwrap();
    let old: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{f}.old")).unwrap()).unwrap();
    assert_eq!(old["count"], 3, "the previous content is copied to .old");
    assert_eq!(quick::get_version(&f, &NoEtcd::None).unwrap(), "1");
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("\\u003c") && text.contains("\\u2028"), "html-safe escapes: {text}");
}

#[test]
fn save_and_load_yaml_by_extension() {
    let directory = scratch("quick_yaml");
    for name in ["c.yaml", "c.YML"] {
        let f = directory.join(name).to_string_lossy().to_string();
        quick::save_config(&sample(), &f, &NoEtcd::None).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("version: '1'") || text.contains("version: \"1\""), "{text}");
        let mut back = Cfg::default();
        quick::load_config(&f, &NoEtcd::None, &mut back).unwrap();
        assert_eq!((back.count, back.name.as_str()), (3, "n <&> \u{2028}"));
        assert_eq!(quick::get_version(&f, &NoEtcd::None).unwrap(), "1");
    }
    let bad = directory.join("bad.yaml");
    std::fs::write(&bad, "version: [unclosed").unwrap();
    assert!(quick::get_version(&bad.to_string_lossy(), &NoEtcd::None).is_err());
}

#[test]
fn load_failures_and_null_documents() {
    let directory = scratch("quick_fail");
    let missing = directory.join("nope.json").to_string_lossy().to_string();
    let mut c = Cfg::default();
    let err = quick::load_config(&missing, &NoEtcd::None, &mut c).unwrap_err();
    assert!(err.to_string().starts_with("open "), "{err}");
    assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    // a directory cannot be read as a file: the OS error text is lower-cased like Go's
    let err = quick::load_config(&directory.to_string_lossy(), &NoEtcd::None, &mut c).unwrap_err().to_string();
    assert!(err.starts_with("open ") && !err.contains("(os error"), "{err}");
    // a null document leaves the value alone (and then fails the version check on the untouched struct)
    let f = directory.join("null.json");
    std::fs::write(&f, "null").unwrap();
    let mut keep = sample();
    quick::load_config(&f.to_string_lossy(), &NoEtcd::None, &mut keep).unwrap();
    assert_eq!(keep.count, 3);
    // Config::Load replaces the data; nulls inside leave members out
    let g = directory.join("load.json");
    std::fs::write(&g, r#"{"version":"2","gone":null,"nested":{"x":null,"y":1},"list":[{"z":null}]}"#).unwrap();
    let mut config = quick::new(&sample()).unwrap();
    config.load(&g.to_string_lossy()).unwrap();
    assert_eq!(config.version(), "2");
    assert_eq!(config.data(), &json!({"version":"2","nested":{"y":1},"list":[{}]}));
    std::fs::write(&g, "null").unwrap();
    config.load(&g.to_string_lossy()).unwrap();
    assert_eq!(config.version(), "2", "a null document is a no-op");
    assert!(config.load(&missing).is_err());
    std::fs::write(&g, "{broken").unwrap();
    assert!(config.load(&g.to_string_lossy()).unwrap_err().to_string().contains("syntax error"));
}

#[test]
fn config_load_reads_yaml_files() {
    let directory = scratch("quick_yaml_load");
    let f = directory.join("held.yaml");
    std::fs::write(&f, "version: '3'\nlist:\n  - 1\n  - 2\n").unwrap();
    let mut c = quick::new(&json!({"version": "0"})).unwrap();
    c.load(&f.to_string_lossy()).unwrap();
    assert_eq!(c.data(), &json!({"version": "3", "list": [1, 2]}));
}

#[test]
fn config_save_writes_the_held_data() {
    let directory = scratch("quick_save");
    let f = directory.join("held.json").to_string_lossy().to_string();
    let c = quick::new(&json!({"version": "9", "k": [1, 2]})).unwrap();
    c.save(&f).unwrap();
    c.save(&f).unwrap();
    assert!(std::path::Path::new(&format!("{f}.old")).exists());
    let mut again = quick::new(&json!({"version": "0"})).unwrap();
    again.load(&f).unwrap();
    assert_eq!(again.data(), c.data());
}

#[test]
fn saved_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let directory = scratch("quick_perm");
    let f = directory.join("deep/er/c.json");
    quick::save_config(&sample(), &f.to_string_lossy(), &NoEtcd::None).unwrap();
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(f.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn save_reports_unwritable_locations() {
    let directory = scratch("quick_ro");
    // a path whose parent is a regular file
    let file = directory.join("plain");
    std::fs::write(&file, "x").unwrap();
    let under_file = file.join("c.json").to_string_lossy().to_string();
    assert!(quick::save_config(&sample(), &under_file, &NoEtcd::None).is_err());
    // the target is a directory: the rename fails and the temporary file is removed
    let target = directory.join("isdir");
    std::fs::create_dir_all(target.join("child")).unwrap();
    let t = target.to_string_lossy().to_string();
    assert!(quick::save_config(&sample(), &t, &NoEtcd::None).is_err());
    let leftovers: Vec<_> = std::fs::read_dir(&directory).unwrap().filter_map(std::result::Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("$tmpfile")).collect();
    assert!(leftovers.is_empty(), "temporary files are cleaned up");
    // an unreadable existing file stops the backup step
    let unreadable = directory.join("dirfile.json");
    std::fs::create_dir(&unreadable).unwrap();
    assert!(quick::save_config(&sample(), &unreadable.to_string_lossy(), &NoEtcd::None).is_err());
}

#[test]
fn a_failing_backup_write_leaves_no_temporary_file() {
    let directory = scratch("quick_backup");
    let f = directory.join("c.json");
    std::fs::write(&f, "{}").unwrap();
    std::fs::create_dir(directory.join("c.json.old")).unwrap(); // the backup cannot replace a directory
    assert!(quick::save_config(&sample(), &f.to_string_lossy(), &NoEtcd::None).is_err());
    let leftovers: Vec<_> = std::fs::read_dir(&directory).unwrap().filter_map(std::result::Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("$tmpfile")).collect();
    assert!(leftovers.is_empty());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "{}", "the config itself is untouched");
}

#[test]
fn saving_to_an_empty_name_fails_cleanly() {
    assert!(quick::save_config(&sample(), "", &NoEtcd::None).is_err());
}

#[test]
fn save_without_a_directory_part_uses_the_current_directory_name() {
    // a bare file name has an empty parent: no directory is created
    let directory = scratch("quick_bare");
    let cwd = std::env::current_dir().unwrap();
    let name = format!("quick_bare_{}.json", std::process::id());
    let full = cwd.join(&name);
    quick::save_config(&sample(), &name, &NoEtcd::None).unwrap();
    assert!(full.exists());
    std::fs::remove_file(&full).unwrap();
    let _ = std::fs::remove_file(format!("{}.old", full.display()));
    drop(directory);
}

// ---- syntax error text ----

#[test]
fn syntax_error_line_is_cut_to_the_terminal_width() {
    let long = b"{\"key\": \"a very long value that does not fit a short terminal\",}";
    let narrow = quick::format_json_syntax_error_width(long, long.len() as i64, Some(20));
    assert!(narrow.starts_with("    1: ") && narrow.ends_with("  <<<<") && narrow.len() < long.len(), "{narrow}");
    let wide = quick::format_json_syntax_error_width(long, long.len() as i64, Some(500));
    assert!(wide.contains("{\"key\""), "a wide terminal shows the whole line: {wide}");
    // carriage returns end the line; newlines restart it
    assert_eq!(quick::format_json_syntax_error_width(b"a\r\nbbb", 6, None), "    1: a  <<<<");
    assert_eq!(quick::format_json_syntax_error_width(b"a\nbb\nccc", 8, None), "    3: ccc  <<<<");
    assert!(quick::format_json_syntax_error(b"{,}", 2).contains("<<<<"));
}

#[test]
fn json_syntax_errors_name_the_offending_line() {
    let directory = scratch("quick_syntax");
    let f = directory.join("bad.json");
    for (doc, line) in [("{\"version\": \"1\",\n \"a\": ,}", "    2:"), ("{\"version\": ", "    1:"), ("", "    1:")] {
        std::fs::write(&f, doc).unwrap();
        let error = quick::get_version(&f.to_string_lossy(), &NoEtcd::None).unwrap_err().to_string();
        assert!(error.starts_with("unable to parse JSON schema due to a syntax error at '") && error.contains(line), "{doc:?}: {error}");
    }
}

#[test]
fn field_types_accessors() {
    let f = quick::Field { name: "n".into(), value: json!(1) };
    assert_eq!((f.name(), f.value()), ("n", &json!(1)));
    assert_eq!(quick::Field::default().name(), "");
}

// ---- etcd storage against an in-memory key value store ----

mod etcd_store {
    use super::*;
    use parking_lot::Mutex;
    use s3lite_config::pkg::quick::ConfigStore;

    /// An in-memory store; `fail` makes every call fail.
    #[derive(Default)]
    struct Mem {
        keys: Mutex<BTreeMap<String, Vec<u8>>>,
        fail: bool,
    }

    #[async_trait::async_trait]
    impl ConfigStore for Mem {
        async fn get(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
            if self.fail {
                return Err(anyhow::anyhow!("boom"));
            }
            Ok(self.keys.lock().get(key).cloned())
        }

        async fn put(&self, key: &str, value: &[u8]) -> anyhow::Result<()> {
            if self.fail {
                return Err(anyhow::anyhow!("boom"));
            }
            self.keys.lock().insert(key.to_string(), value.to_vec());
            Ok(())
        }

        fn endpoints(&self) -> Vec<String> {
            vec!["http://127.0.0.1:2379".to_string()]
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        client: Arc<Mem>,
    }

    fn rig(fail: bool) -> Rig {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        Rig { rt, client: Arc::new(Mem { keys: Mutex::new(BTreeMap::new()), fail }) }
    }

    impl Rig {
        /// Runs a blocking quick call on the runtime's blocking pool (quick bridges to async with block_on).
        fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> T {
            self.rt.block_on(async { tokio::task::spawn_blocking(f).await.unwrap() })
        }
    }

    #[test]
    fn save_and_load_through_etcd() {
        let r = rig(false);
        let c = r.client.clone();
        let loaded = r.run(move || {
            quick::save_config(&sample(), "/config/config.json", &c).unwrap();
            let mut back = Cfg::default();
            let config = quick::load_config("/config/config.json", &c, &mut back).unwrap();
            (config.version(), back.count, quick::get_version("/config/config.json", &c).unwrap())
        });
        assert_eq!(loaded, ("1".to_string(), 3, "1".to_string()));
        let stored = String::from_utf8(r.client.keys.lock().get("/config/config.json").cloned().unwrap()).unwrap();
        assert!(stored.contains("\"version\": \"1\""), "{stored}");
    }

    #[test]
    fn every_client_holder_form_is_accepted() {
        let r = rig(false);
        let c = r.client.clone();
        r.run(move || {
            let shared: Option<Arc<Mem>> = Some(c.clone());
            let locked = parking_lot::RwLock::new(Some(c.clone()));
            let lazy = std::sync::LazyLock::new({
                let c = c.clone();
                move || Some(c)
            });
            quick::save_config(&sample(), "/k1", &shared).unwrap();
            quick::save_config(&sample(), "/k2", &locked).unwrap();
            quick::save_config(&sample(), "/k3", &lazy).unwrap();
            quick::save_config(&sample(), "/k4", &c).unwrap();
            assert_eq!(quick::get_version("/k4", &locked).unwrap(), "1");
            // without a client the same path is a local file, which does not exist
            let none: parking_lot::RwLock<Option<Arc<Mem>>> = parking_lot::RwLock::new(None);
            assert!(quick::get_version("/k4", &none).is_err());
        });
        assert_eq!(r.client.keys.lock().len(), 4);
    }

    #[test]
    fn a_missing_key_is_not_exist() {
        let r = rig(false);
        let c = r.client.clone();
        let err = r.run(move || quick::get_version("/absent", &c).unwrap_err());
        assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn config_load_and_save_use_the_client_of_the_config() {
        let r = rig(false);
        let c = r.client.clone();
        let data = r.run(move || {
            let mut config = quick::new(&sample()).unwrap();
            let mut back = Cfg::default();
            // LoadConfig hands the client on to the returned Config
            quick::save_config(&sample(), "/cfg", &c).unwrap();
            let mut held = quick::load_config("/cfg", &c, &mut back).unwrap();
            held.save("/cfg2").unwrap();
            held.load("/cfg2").unwrap();
            config.load("/cfg2").ok();
            held.data().clone()
        });
        assert_eq!(data["version"], "1");
        assert!(r.client.keys.lock().contains_key("/cfg2"));
    }

    #[test]
    fn store_failures_are_reported_with_the_endpoints() {
        let r = rig(true);
        let c = r.client.clone();
        let error = r.run(move || quick::save_config(&sample(), "/x", &c).unwrap_err().to_string());
        assert!(error.contains("unexpected error") && error.contains("please check your endpoints [http://127.0.0.1:"), "{error}");
        let c = r.client.clone();
        let error = r.run(move || quick::get_version("/x", &c).unwrap_err().to_string());
        assert!(error.contains("unexpected error"), "{error}");
    }

    #[test]
    fn etcd_error_texts() {
        let eps = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
        let e = quick::etcd_error_for(&eps, anyhow::anyhow!("context deadline exceeded")).to_string();
        assert_eq!(e, "etcd setup is unreachable, please check your endpoints [http://a:2379 http://b:2379]");
        let e = quick::etcd_error_for(&eps[..1], anyhow::anyhow!("denied")).to_string();
        assert_eq!(e, "unexpected error denied returned by etcd setup, please check your endpoints [http://a:2379]");
    }
}
