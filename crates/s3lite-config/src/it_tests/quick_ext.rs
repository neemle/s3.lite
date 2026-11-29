//! `pkg::quick` loading beyond the Go diff fixtures: null documents, unreadable files and the config files that live in etcd.
use crate::it_tests::common::scratch;
use crate::it_tests::Cfg;
use crate::pkg::quick;
use std::collections::BTreeMap;
use std::sync::Arc;

type NoEtcd = Option<Arc<dyn crate::pkg::quick::ConfigStore>>;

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
    // a directory cannot be read as a file: the OS error text is lower-cased like Go's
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

// ---- etcd storage against an in-memory key value store ----

mod etcd_store {
    use super::*;
    use parking_lot::Mutex;
    use crate::pkg::quick::ConfigStore;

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
    fn a_null_store_value_preserves_preseeded_configs_for_concrete_and_trait_stores() {
        let rig = rig(None);
        rig.store.keys.lock().insert("/config/config.json".into(), b"null".to_vec());
        let concrete = Some(rig.store.clone());
        let dynamic: Option<Arc<dyn ConfigStore>> = Some(rig.store.clone());
        let loaded = rig.run(move || {
            let mut from_concrete = Cfg { version: "7".into(), count: 5, ..Default::default() };
            quick::load_config("/config/config.json", &concrete, &mut from_concrete).unwrap();
            let mut from_dynamic = Cfg { version: "8".into(), count: 6, ..Default::default() };
            quick::load_config("/config/config.json", &dynamic, &mut from_dynamic).unwrap();
            (from_concrete.version, from_concrete.count, from_dynamic.version, from_dynamic.count)
        });
        assert_eq!(loaded, ("7".to_string(), 5, "8".to_string(), 6));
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
