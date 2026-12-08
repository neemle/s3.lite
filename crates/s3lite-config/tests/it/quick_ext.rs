//! `pkg::quick` loading beyond the reference diff fixtures: null documents, unreadable files, the syntax error
//! text on a terminal and the config files that live in etcd.
use crate::common::{child_case, run_child, scratch};
use crate::Cfg;
use s3lite_config::pkg::quick;
use std::collections::BTreeMap;
use std::sync::Arc;

type NoEtcd = Option<Arc<dyn s3lite_config::pkg::quick::ConfigStore>>;

fn sample() -> Cfg {
    Cfg { version: "1".into(), name: "n <&>".into(), count: 3, ratio: 2.5, on: true, tags: Some(vec!["a".into(), "b".into()]), ..Default::default() }
}

#[test]
fn a_null_document_leaves_the_value_alone() {
    let directory = scratch("quick_null");
    let file = directory.join("null.json");
    std::fs::write(&file, "null").unwrap();
    let mut keep = sample();
    quick::load_config(&file.to_string_lossy(), &NoEtcd::None, &mut keep).unwrap();
    assert_eq!(keep.count, 3);
    // the untouched default value passes the version check too: its version is an empty string
    let mut empty = Cfg::default();
    quick::load_config(&file.to_string_lossy(), &NoEtcd::None, &mut empty).unwrap();
    assert_eq!(empty.version, "");
}

#[test]
fn unreadable_files_report_an_os_style_error() {
    let directory = scratch("quick_fail");
    let missing = directory.join("nope.json").to_string_lossy().to_string();
    let mut value = Cfg::default();
    let error = quick::load_config(&missing, &NoEtcd::None, &mut value).unwrap_err();
    assert!(error.to_string().starts_with("open "), "{error}");
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    // a directory cannot be read as a file: the OS error text is lower-cased like the reference's
    let error = quick::load_config(&directory.to_string_lossy(), &NoEtcd::None, &mut value).unwrap_err().to_string();
    assert!(error.starts_with("open ") && error.ends_with(": is a directory"), "{error}");
}

#[test]
fn json_syntax_errors_name_the_offending_line() {
    let directory = scratch("quick_syntax");
    let file = directory.join("bad.json");
    for (document, line) in [("{\"version\": \"1\",\n \"a\": ,}", "    2:"), ("{\"version\": ", "    1:"), ("", "    1:")] {
        std::fs::write(&file, document).unwrap();
        let mut value = Cfg::default();
        let error = quick::load_config(&file.to_string_lossy(), &NoEtcd::None, &mut value).unwrap_err().to_string();
        assert!(error.starts_with("unable to parse JSON schema due to a syntax error at '") && error.contains(line), "{document:?}: {error}");
    }
}

// ---- the width of the terminal on stdout ----

/// Entry point of the child process (ignored in normal runs): stdout becomes a pseudo terminal of the given width,
/// then a broken config file is loaded and the error text is printed to stderr.
#[test]
#[ignore]
fn child_entry() {
    let Some(case) = child_case() else { return };
    let columns: u16 = match case.as_str() {
        "unsized_terminal" => 0,
        "wide_terminal" => 100,
        other => panic!("unknown case {other}"),
    };
    let size = libc::winsize { ws_row: 24, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    let (mut master, mut slave) = (0, 0);
    // SAFETY: the out pointers are valid, name and termios are optional; the descriptors stay open for the whole run.
    unsafe {
        assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size), 0);
        assert_eq!(libc::dup2(slave, 1), 1);
    }
    let file = scratch("quick_tty").join("bad.json");
    std::fs::write(&file, "{\"version\": \"1\", \"a very long key that is longer than a short terminal\": ,}").unwrap();
    let mut value = Cfg::default();
    let error = quick::load_config(&file.to_string_lossy(), &NoEtcd::None, &mut value).unwrap_err();
    eprintln!("ERROR<<{error}>>");
}

/// The line of the syntax error text between the line number and the marker.
fn shown_line(case: &str) -> String {
    let stderr = run_child("quick_ext::child_entry", case).stderr;
    let text = stderr.split("ERROR<<").nth(1).and_then(|rest| rest.split(">>").next()).unwrap_or_default().to_string();
    text.split("    1: ").nth(1).and_then(|rest| rest.strip_suffix("  <<<<'")).unwrap_or_else(|| panic!("no error line in {stderr}")).to_string()
}

#[test]
fn a_terminal_without_a_size_counts_as_25_columns() {
    // 13 columns go to the line number and the marker: the last 12 bytes of the line remain
    assert_eq!(shown_line("unsized_terminal").len(), 12);
}

#[test]
fn the_error_line_is_cut_to_the_width_of_the_terminal() {
    let wide = shown_line("wide_terminal");
    assert!(wide.len() > 12 && wide.starts_with("{\"version\": \"1\", \"a very long key"), "{wide}");
    assert!(wide.ends_with(&shown_line("unsized_terminal")), "the narrow line is the end of the wide one");
}

// ---- etcd storage against an in-memory key value store ----

mod etcd_store {
    use super::*;
    use parking_lot::Mutex;
    use s3lite_config::pkg::quick::ConfigStore;

    /// An in-memory store; `failure` is the text every call fails with.
    #[derive(Default)]
    struct Mem {
        keys: Mutex<BTreeMap<String, Vec<u8>>>,
        failure: Option<&'static str>,
    }

    #[async_trait::async_trait]
    impl ConfigStore for Mem {
        async fn get(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>> {
            if let Some(failure) = self.failure {
                return Err(anyhow::anyhow!(failure));
            }
            Ok(self.keys.lock().get(key).cloned())
        }

        fn endpoints(&self) -> Vec<String> {
            vec!["http://127.0.0.1:2379".to_string()]
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        store: Arc<Mem>,
    }

    fn rig(failure: Option<&'static str>) -> Rig {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        Rig { rt, store: Arc::new(Mem { keys: Mutex::new(BTreeMap::new()), failure }) }
    }

    impl Rig {
        /// Runs a blocking quick call on the runtime's blocking pool (quick bridges to async with block_on).
        fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
            self.rt.block_on(async { tokio::task::spawn_blocking(work).await.unwrap() })
        }
    }

    #[test]
    fn a_config_is_loaded_from_the_store() {
        let rig = rig(None);
        rig.store.keys.lock().insert("/config/config.json".into(), br#"{"VERSION":"7","count":5}"#.to_vec());
        let concrete = Some(rig.store.clone());
        let dynamic: Option<Arc<dyn ConfigStore>> = Some(rig.store.clone());
        let loaded = rig.run(move || {
            let mut from_concrete = Cfg::default();
            quick::load_config("/config/config.json", &concrete, &mut from_concrete).unwrap();
            let mut from_dynamic = Cfg::default();
            quick::load_config("/config/config.json", &dynamic, &mut from_dynamic).unwrap();
            (from_concrete.version, from_concrete.count, from_dynamic.version)
        });
        assert_eq!(loaded, ("7".to_string(), 5, "7".to_string()));
    }

    #[test]
    fn a_missing_key_is_not_exist() {
        let rig = rig(None);
        let store: Option<Arc<dyn ConfigStore>> = Some(rig.store.clone());
        let error = rig.run(move || quick::load_config("/absent", &store, &mut Cfg::default()).unwrap_err());
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn store_failures_are_reported_with_the_endpoints() {
        let rig = rig(Some("boom"));
        let store: Option<Arc<dyn ConfigStore>> = Some(rig.store.clone());
        let error = rig.run(move || quick::load_config("/x", &store, &mut Cfg::default()).unwrap_err().to_string());
        assert_eq!(error, "unexpected error boom returned by etcd setup, please check your endpoints [http://127.0.0.1:2379]");
        let rig = self::rig(Some("context deadline exceeded"));
        let store: Option<Arc<dyn ConfigStore>> = Some(rig.store.clone());
        let error = rig.run(move || quick::load_config("/x", &store, &mut Cfg::default()).unwrap_err().to_string());
        assert_eq!(error, "etcd setup is unreachable, please check your endpoints [http://127.0.0.1:2379]");
    }
}
