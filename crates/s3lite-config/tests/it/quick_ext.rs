//! `pkg::quick` beyond the Go diff fixtures: encodings, file handling, YAML, etcd storage and the diff helpers.
use crate::common::scratch;
use crate::{Cfg, Inner};
use s3lite_config::pkg::quick;
use s3lite_gostd::vendor::etcd;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

type NoEtcd = Option<Arc<etcd::Client>>;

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
    let text = String::from_utf8(quick::goMarshalIndent(&v).unwrap()).unwrap();
    let want = "{\n\t\"a\": [\n\t\t1,\n\t\t2.5,\n\t\ttrue,\n\t\tnull,\n\t\t\"x\"\n\t],\n\t\"b\": {},\n\t\"c\": [],\n\t\"d\": {\n\t\t\"e\": \"q\\u003c\\u003e\\u0026\"\n\t}\n}";
    assert_eq!(text, want);
    assert_eq!(quick::goMarshalIndent(&json!("\u{2028}\u{2029}")).unwrap(), b"\"\\u2028\\u2029\"");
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
        let got = String::from_utf8(quick::goMarshalIndent(&v).unwrap()).unwrap();
        assert_eq!(got, want, "{v}");
    }
}

#[test]
fn new_requires_a_struct_with_a_string_version() {
    let c = quick::New(&sample()).unwrap();
    assert_eq!(c.Version(), "1");
    assert_eq!(c.Data()["name"], "n <&> \u{2028}");
    assert!(c.String().contains("\n\t\"count\": 3"), "{}", c.String());
    assert!(format!("{c:?}").starts_with("Config {"));
    assert!(quick::New(&vec![1, 2]).unwrap_err().to_string().contains("must be struct type"));
    assert!(quick::New(&crate::NoVer::default()).unwrap_err().to_string().contains("must have field"));
    assert!(quick::New(&crate::BadVer { version: 1 }).unwrap_err().to_string().contains("must be a string"));
    assert!(quick::CheckData(&json!({"version": "x"})).is_ok());
    assert!(quick::CheckData(&json!({"version": 1})).is_err());
    assert!(quick::CheckData(&json!(1)).is_err());
    assert_eq!(quick::Config::default().Version(), "", "no data, no version");
}

#[test]
fn diff_compares_names_and_deep_diff_compares_values() {
    let a = quick::New(&sample()).unwrap();
    let mut other = sample();
    other.name = "different".into();
    let b = quick::New(&other).unwrap();
    assert!(a.Diff(&b).unwrap().is_empty(), "the same fields");
    let deep = a.DeepDiff(&b).unwrap();
    let names: Vec<_> = deep.iter().map(|f| f.Name()).collect();
    assert_eq!(names, vec!["name"]);
    assert_eq!(deep[0].Value(), &json!("n <&> \u{2028}"));
    let small = quick::New(&crate::Cfg { version: "1".into(), ..Default::default() }).unwrap();
    let only_in_a = a.Diff(&quick::New(&json!({"version": "1"})).unwrap()).unwrap();
    assert!(only_in_a.iter().any(|f| f.Name() == "tags"));
    assert!(small.Diff(&a).unwrap().is_empty());
    let empty = quick::Config::default();
    assert!(empty.Diff(&a).is_err());
    assert!(a.Diff(&empty).is_err());
    assert!(empty.DeepDiff(&a).is_err());
    assert!(a.DeepDiff(&empty).is_err());
}

// ---- files ----

#[test]
fn save_then_load_round_trips_json_and_keeps_a_backup() {
    let dir = scratch("quick_json");
    let f = dir.join("sub/dir/config.json").to_string_lossy().to_string();
    quick::SaveConfig(&sample(), &f, &NoEtcd::None).unwrap();
    let mut back = Cfg::default();
    let c = quick::LoadConfig(&f, &NoEtcd::None, &mut back).unwrap();
    assert_eq!(c.Version(), "1");
    assert_eq!((back.name.as_str(), back.count, back.ratio, back.inner.a), ("n <&> \u{2028}", 3, 2.5, 7));
    assert_eq!(back.m.unwrap()["k"], "v");
    assert!(!std::path::Path::new(&format!("{f}.old")).exists(), "no backup for the first save");
    let mut second = sample();
    second.count = 4;
    quick::SaveConfig(&second, &f, &NoEtcd::None).unwrap();
    let old: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{f}.old")).unwrap()).unwrap();
    assert_eq!(old["count"], 3, "the previous content is copied to .old");
    assert_eq!(quick::GetVersion(&f, &NoEtcd::None).unwrap(), "1");
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("\\u003c") && text.contains("\\u2028"), "html-safe escapes: {text}");
}

#[test]
fn save_and_load_yaml_by_extension() {
    let dir = scratch("quick_yaml");
    for name in ["c.yaml", "c.YML"] {
        let f = dir.join(name).to_string_lossy().to_string();
        quick::SaveConfig(&sample(), &f, &NoEtcd::None).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("version: '1'") || text.contains("version: \"1\""), "{text}");
        let mut back = Cfg::default();
        quick::LoadConfig(&f, &NoEtcd::None, &mut back).unwrap();
        assert_eq!((back.count, back.name.as_str()), (3, "n <&> \u{2028}"));
        assert_eq!(quick::GetVersion(&f, &NoEtcd::None).unwrap(), "1");
    }
    let bad = dir.join("bad.yaml");
    std::fs::write(&bad, "version: [unclosed").unwrap();
    assert!(quick::GetVersion(&bad.to_string_lossy(), &NoEtcd::None).is_err());
}

#[test]
fn load_failures_and_null_documents() {
    let dir = scratch("quick_fail");
    let missing = dir.join("nope.json").to_string_lossy().to_string();
    let mut c = Cfg::default();
    let err = quick::LoadConfig(&missing, &NoEtcd::None, &mut c).unwrap_err();
    assert!(err.to_string().starts_with("open "), "{err}");
    assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    // a directory cannot be read as a file: the OS error text is lower-cased like Go's
    let err = quick::LoadConfig(&dir.to_string_lossy(), &NoEtcd::None, &mut c).unwrap_err().to_string();
    assert!(err.starts_with("open ") && !err.contains("(os error"), "{err}");
    // a null document leaves the value alone (and then fails the version check on the untouched struct)
    let f = dir.join("null.json");
    std::fs::write(&f, "null").unwrap();
    let mut keep = sample();
    quick::LoadConfig(&f.to_string_lossy(), &NoEtcd::None, &mut keep).unwrap();
    assert_eq!(keep.count, 3);
    // Config::Load replaces the data; nulls inside leave members out
    let g = dir.join("load.json");
    std::fs::write(&g, r#"{"version":"2","gone":null,"nested":{"x":null,"y":1},"list":[{"z":null}]}"#).unwrap();
    let mut cfg = quick::New(&sample()).unwrap();
    cfg.Load(&g.to_string_lossy()).unwrap();
    assert_eq!(cfg.Version(), "2");
    assert_eq!(cfg.Data(), &json!({"version":"2","nested":{"y":1},"list":[{}]}));
    std::fs::write(&g, "null").unwrap();
    cfg.Load(&g.to_string_lossy()).unwrap();
    assert_eq!(cfg.Version(), "2", "a null document is a no-op");
    assert!(cfg.Load(&missing).is_err());
    std::fs::write(&g, "{broken").unwrap();
    assert!(cfg.Load(&g.to_string_lossy()).unwrap_err().to_string().contains("syntax error"));
}

#[test]
fn config_load_reads_yaml_files() {
    let dir = scratch("quick_yaml_load");
    let f = dir.join("held.yaml");
    std::fs::write(&f, "version: '3'\nlist:\n  - 1\n  - 2\n").unwrap();
    let mut c = quick::New(&json!({"version": "0"})).unwrap();
    c.Load(&f.to_string_lossy()).unwrap();
    assert_eq!(c.Data(), &json!({"version": "3", "list": [1, 2]}));
}

#[test]
fn config_save_writes_the_held_data() {
    let dir = scratch("quick_save");
    let f = dir.join("held.json").to_string_lossy().to_string();
    let c = quick::New(&json!({"version": "9", "k": [1, 2]})).unwrap();
    c.Save(&f).unwrap();
    c.Save(&f).unwrap();
    assert!(std::path::Path::new(&format!("{f}.old")).exists());
    let mut again = quick::New(&json!({"version": "0"})).unwrap();
    again.Load(&f).unwrap();
    assert_eq!(again.Data(), c.Data());
}

#[cfg(unix)]
#[test]
fn saved_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("quick_perm");
    let f = dir.join("deep/er/c.json");
    quick::SaveConfig(&sample(), &f.to_string_lossy(), &NoEtcd::None).unwrap();
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(f.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
}

#[cfg(unix)]
#[test]
fn save_reports_unwritable_locations() {
    let dir = scratch("quick_ro");
    // a path whose parent is a regular file
    let file = dir.join("plain");
    std::fs::write(&file, "x").unwrap();
    let under_file = file.join("c.json").to_string_lossy().to_string();
    assert!(quick::SaveConfig(&sample(), &under_file, &NoEtcd::None).is_err());
    // the target is a directory: the rename fails and the temporary file is removed
    let target = dir.join("isdir");
    std::fs::create_dir_all(target.join("child")).unwrap();
    let t = target.to_string_lossy().to_string();
    assert!(quick::SaveConfig(&sample(), &t, &NoEtcd::None).is_err());
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("$tmpfile")).collect();
    assert!(leftovers.is_empty(), "temporary files are cleaned up");
    // an unreadable existing file stops the backup step
    let unreadable = dir.join("dirfile.json");
    std::fs::create_dir(&unreadable).unwrap();
    assert!(quick::SaveConfig(&sample(), &unreadable.to_string_lossy(), &NoEtcd::None).is_err());
}

#[cfg(unix)]
#[test]
fn a_failing_backup_write_leaves_no_temporary_file() {
    let dir = scratch("quick_backup");
    let f = dir.join("c.json");
    std::fs::write(&f, "{}").unwrap();
    std::fs::create_dir(dir.join("c.json.old")).unwrap(); // the backup cannot replace a directory
    assert!(quick::SaveConfig(&sample(), &f.to_string_lossy(), &NoEtcd::None).is_err());
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("$tmpfile")).collect();
    assert!(leftovers.is_empty());
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "{}", "the config itself is untouched");
}

#[test]
fn saving_to_an_empty_name_fails_cleanly() {
    assert!(quick::SaveConfig(&sample(), "", &NoEtcd::None).is_err());
}

#[test]
fn save_without_a_directory_part_uses_the_current_directory_name() {
    // a bare file name has an empty parent: no directory is created
    let dir = scratch("quick_bare");
    let cwd = std::env::current_dir().unwrap();
    let name = format!("quick_bare_{}.json", std::process::id());
    let full = cwd.join(&name);
    quick::SaveConfig(&sample(), &name, &NoEtcd::None).unwrap();
    assert!(full.exists());
    std::fs::remove_file(&full).unwrap();
    let _ = std::fs::remove_file(format!("{}.old", full.display()));
    drop(dir);
}

// ---- syntax error text ----

#[test]
fn syntax_error_line_is_cut_to_the_terminal_width() {
    let long = b"{\"key\": \"a very long value that does not fit a short terminal\",}";
    let narrow = quick::FormatJSONSyntaxErrorWidth(long, long.len() as i64, Some(20));
    assert!(narrow.starts_with("    1: ") && narrow.ends_with("  <<<<") && narrow.len() < long.len(), "{narrow}");
    let wide = quick::FormatJSONSyntaxErrorWidth(long, long.len() as i64, Some(500));
    assert!(wide.contains("{\"key\""), "a wide terminal shows the whole line: {wide}");
    // carriage returns end the line; newlines restart it
    assert_eq!(quick::FormatJSONSyntaxErrorWidth(b"a\r\nbbb", 6, None), "    1: a  <<<<");
    assert_eq!(quick::FormatJSONSyntaxErrorWidth(b"a\nbb\nccc", 8, None), "    3: ccc  <<<<");
    assert!(quick::FormatJSONSyntaxError(b"{,}", 2).contains("<<<<"));
}

#[test]
fn json_syntax_errors_name_the_offending_line() {
    let dir = scratch("quick_syntax");
    let f = dir.join("bad.json");
    for (doc, line) in [("{\"version\": \"1\",\n \"a\": ,}", "    2:"), ("{\"version\": ", "    1:"), ("", "    1:")] {
        std::fs::write(&f, doc).unwrap();
        let err = quick::GetVersion(&f.to_string_lossy(), &NoEtcd::None).unwrap_err().to_string();
        assert!(err.starts_with("unable to parse JSON schema due to a syntax error at '") && err.contains(line), "{doc:?}: {err}");
    }
}

#[test]
fn field_types_accessors() {
    let f = quick::Field { name: "n".into(), value: json!(1) };
    assert_eq!((f.Name(), f.Value()), ("n", &json!(1)));
    assert_eq!(quick::Field::default().Name(), "");
}

// ---- etcd storage against a mock of the gateway ----

mod etcd_store {
    use super::*;
    use base64::Engine as _;
    use parking_lot::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn b64(b: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(b)
    }

    fn unb64(v: &serde_json::Value) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(v.as_str().unwrap_or("")).unwrap()
    }

    /// `mode`: 0 normal, 1 range answers with a different key, 2 every call fails with HTTP 500.
    async fn gateway(store: Arc<Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>, mode: u8) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let store = store.clone();
                tokio::spawn(async move {
                    let (path, body) = read_request(&mut s).await;
                    let (status, reply) = answer(&store, mode, &path, &body);
                    let msg = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
                    let _ = s.write_all(msg.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    async fn read_request(s: &mut tokio::net::TcpStream) -> (String, serde_json::Value) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = s.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                return (String::new(), json!({}));
            }
            buf.extend_from_slice(&tmp[..n]);
            let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&buf[..h]).to_string();
            let cl: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
            if buf.len() >= h + 4 + cl {
                let path = head.split_whitespace().nth(1).unwrap().to_string();
                return (path, serde_json::from_slice(&buf[h + 4..h + 4 + cl]).unwrap_or(json!({})));
            }
        }
    }

    fn answer(store: &Mutex<BTreeMap<Vec<u8>, Vec<u8>>>, mode: u8, path: &str, body: &serde_json::Value) -> (&'static str, String) {
        if mode == 2 && path != "/v3/maintenance/status" {
            return ("500 Internal Server Error", r#"{"error":"boom","code":2,"message":"boom"}"#.to_string());
        }
        match path {
            "/v3/kv/put" => {
                store.lock().insert(unb64(&body["key"]), unb64(&body["value"]));
                ("200 OK", r#"{"header":{"revision":"1"}}"#.to_string())
            }
            "/v3/kv/range" => {
                let key = unb64(&body["key"]);
                let found = store.lock().get(&key).cloned();
                match found {
                    None => ("200 OK", r#"{"header":{"revision":"1"},"count":"0"}"#.to_string()),
                    Some(v) => {
                        let shown = if mode == 1 { b"/other".to_vec() } else { key };
                        ("200 OK", format!(r#"{{"header":{{"revision":"1"}},"kvs":[{{"key":"{}","value":"{}"}}],"count":"1"}}"#, b64(&shown), b64(&v)))
                    }
                }
            }
            _ => ("200 OK", "{}".to_string()),
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        client: Arc<etcd::Client>,
        store: Arc<Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>,
    }

    fn rig(mode: u8) -> Rig {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let store = Arc::new(Mutex::new(BTreeMap::new()));
        let client = rt.block_on(async {
            let ep = gateway(store.clone(), mode).await;
            let cfg = etcd::Config { Endpoints: vec![ep], DialTimeout: std::time::Duration::from_secs(2), ..Default::default() };
            Arc::new(etcd::New(cfg).await.unwrap())
        });
        Rig { rt, client, store }
    }

    impl Rig {
        /// Runs a blocking quick call on the runtime's blocking pool (quick bridges to async with block_on).
        fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> T {
            self.rt.block_on(async { tokio::task::spawn_blocking(f).await.unwrap() })
        }
    }

    #[test]
    fn save_and_load_through_etcd() {
        let r = rig(0);
        let c = r.client.clone();
        let loaded = r.run(move || {
            quick::SaveConfig(&sample(), "/config/config.json", &c).unwrap();
            let mut back = Cfg::default();
            let cfg = quick::LoadConfig("/config/config.json", &c, &mut back).unwrap();
            (cfg.Version(), back.count, quick::GetVersion("/config/config.json", &c).unwrap())
        });
        assert_eq!(loaded, ("1".to_string(), 3, "1".to_string()));
        let stored = String::from_utf8(r.store.lock().get(b"/config/config.json".as_slice()).cloned().unwrap()).unwrap();
        assert!(stored.contains("\"version\": \"1\""), "{stored}");
    }

    #[test]
    fn every_client_holder_form_is_accepted() {
        let r = rig(0);
        let c = r.client.clone();
        r.run(move || {
            let shared: Option<Arc<etcd::Client>> = Some(c.clone());
            let locked = parking_lot::RwLock::new(Some(c.clone()));
            let lazy = once_cell::sync::Lazy::new({
                let c = c.clone();
                move || Some(c.clone())
            });
            quick::SaveConfig(&sample(), "/k1", &shared).unwrap();
            quick::SaveConfig(&sample(), "/k2", &locked).unwrap();
            quick::SaveConfig(&sample(), "/k3", &lazy).unwrap();
            quick::SaveConfig(&sample(), "/k4", &c).unwrap();
            assert_eq!(quick::GetVersion("/k4", &locked).unwrap(), "1");
            // without a client the same path is a local file, which does not exist
            let none: parking_lot::RwLock<Option<Arc<etcd::Client>>> = parking_lot::RwLock::new(None);
            assert!(quick::GetVersion("/k4", &none).is_err());
        });
        assert_eq!(r.store.lock().len(), 4);
    }

    #[test]
    fn a_missing_key_is_not_exist() {
        let r = rig(0);
        let c = r.client.clone();
        let err = r.run(move || quick::GetVersion("/absent", &c).unwrap_err());
        assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn config_load_and_save_use_the_client_of_the_config() {
        let r = rig(0);
        let c = r.client.clone();
        let data = r.run(move || {
            let mut cfg = quick::New(&sample()).unwrap();
            let mut back = Cfg::default();
            // LoadConfig hands the client on to the returned Config
            quick::SaveConfig(&sample(), "/cfg", &c).unwrap();
            let mut held = quick::LoadConfig("/cfg", &c, &mut back).unwrap();
            held.Save("/cfg2").unwrap();
            held.Load("/cfg2").unwrap();
            cfg.Load("/cfg2").ok();
            held.Data().clone()
        });
        assert_eq!(data["version"], "1");
        assert!(r.store.lock().contains_key(b"/cfg2".as_slice()));
    }

    #[test]
    fn gateway_failures_are_reported_with_the_endpoints() {
        let r = rig(2);
        let c = r.client.clone();
        let err = r.run(move || quick::SaveConfig(&sample(), "/x", &c).unwrap_err().to_string());
        assert!(err.contains("unexpected error") && err.contains("please check your endpoints [http://127.0.0.1:"), "{err}");
        let c = r.client.clone();
        let err = r.run(move || quick::GetVersion("/x", &c).unwrap_err().to_string());
        assert!(err.contains("unexpected error"), "{err}");
    }

    #[test]
    fn a_range_answer_for_another_key_is_not_exist() {
        let r = rig(1);
        let c = r.client.clone();
        let err = r.run(move || {
            quick::SaveConfig(&sample(), "/mine", &c).unwrap();
            quick::GetVersion("/mine", &c).unwrap_err()
        });
        assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn etcd_error_texts() {
        let eps = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
        let e = quick::EtcdErrorFor(&eps, anyhow::anyhow!("context deadline exceeded")).to_string();
        assert_eq!(e, "etcd setup is unreachable, please check your endpoints [http://a:2379 http://b:2379]");
        let e = quick::EtcdErrorFor(&eps[..1], anyhow::anyhow!("denied")).to_string();
        assert_eq!(e, "unexpected error denied returned by etcd setup, please check your endpoints [http://a:2379]");
    }
}
