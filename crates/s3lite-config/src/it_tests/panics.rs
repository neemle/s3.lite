//! Panic paths: a callback or a holder of a config lock that panics must not poison the shared configuration state.
use crate::it_tests::common::{clean, kvs, log_capture};
use crate::internal::config::{self, storageclass as sc};
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;

#[test]
fn a_panicking_log_hook_surfaces_to_the_caller_and_leaves_the_lookup_usable() {
    let log = log_capture();
    let _e = clean();
    let mut k = sc::DEFAULT_KVS.clone();
    k.set("inline_block", "256KiB");
    log.panic_next.store(true, Ordering::SeqCst);
    let caught = catch_panic(|| sc::lookup_config(&k, 8).map(|config| config.standard.parity));
    assert_eq!(caught.unwrap_err(), "log hook failed for 256KiB");
    // the next lookup works and logs again
    let n = log.lines.lock().len();
    let config = sc::lookup_config(&k, 8).unwrap();
    assert_eq!(config.standard.parity, 4, "8 drives default to 4 parity");
    assert_eq!(log.lines.lock().len(), n + 1);
}

#[test]
fn registry_lock_holders_that_panic_leave_the_registry_readable() {
    let _e = clean();
    let caught = catch_panic(|| {
        let _g = config::DEFAULT_KVS.write();
        panic!("registry writer failed");
    });
    assert_eq!(caught.unwrap_err(), "registry writer failed");
    assert!(config::DEFAULT_KVS.read().contains_key("api"));
    let caught = catch_panic(|| {
        let _g = config::HELP_SUB_SYS_MAP.write();
        panic!("help writer failed");
    });
    assert!(caught.is_err());
    let test_config = config::new();
    assert_eq!(test_config.kv("api", "_").get_value("requests_max"), "0");
    assert_eq!(kvs(&[]).len(), 0);
}

#[test]
fn a_panicking_reader_stops_config_parsing_without_corrupting_the_config() {
    struct Boom;
    impl std::io::Read for Boom {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("reader failed");
        }
    }
    let _e = clean();
    let mut test_config = config::new();
    let before = test_config.duplicate();
    let caught = catch_panic(|| test_config.read_config(&mut Boom));
    assert_eq!(caught.unwrap_err(), "reader failed");
    assert_eq!(test_config, before, "the config is unchanged after the failed read");
    test_config.read_config(&mut "api requests_max=2\n".as_bytes()).unwrap();
    assert_eq!(test_config.kv("api", "_").get_value("requests_max"), "2");
}
