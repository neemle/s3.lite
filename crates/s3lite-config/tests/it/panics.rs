//! Panic paths: a callback or a holder of a config lock that panics must not poison the shared configuration state.
use crate::common::{clean, kvs, log_capture};
use s3lite_config::internal::config::{self, storageclass as sc};
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;

#[test]
fn a_panicking_log_hook_surfaces_to_the_caller_and_leaves_the_lookup_usable() {
    let log = log_capture();
    let _e = clean();
    let mut k = sc::DEFAULT_KVS.clone();
    k.set("inline_block", "256KiB");
    log.panic_next.store(true, Ordering::SeqCst);
    let r = catch_panic(|| sc::lookup_config(&k, 8).map(|c| c.standard.parity));
    assert_eq!(r.unwrap_err(), "log hook failed for 256KiB");
    // the next lookup works and logs again
    let n = log.lines.lock().len();
    let c = sc::lookup_config(&k, 8).unwrap();
    assert_eq!(c.standard.parity, 4, "8 drives default to 4 parity");
    assert_eq!(log.lines.lock().len(), n + 1);
}

#[test]
fn registry_lock_holders_that_panic_leave_the_registry_readable() {
    let _e = clean();
    let r = catch_panic(|| {
        let _g = config::DEFAULT_KVS.write();
        panic!("registry writer failed");
    });
    assert_eq!(r.unwrap_err(), "registry writer failed");
    assert!(config::DEFAULT_KVS.read().contains_key("api"));
    let r = catch_panic(|| {
        let _g = config::HELP_SUB_SYS_MAP.write();
        panic!("help writer failed");
    });
    assert!(r.is_err());
    let c = config::new();
    assert_eq!(c.kv("api", "_").get_value("requests_max"), "0");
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
    let mut c = config::new();
    let before = c.duplicate();
    let r = catch_panic(|| c.read_config(&mut Boom));
    assert_eq!(r.unwrap_err(), "reader failed");
    assert_eq!(c, before, "the config is unchanged after the failed read");
    c.read_config(&mut "api requests_max=2\n".as_bytes()).unwrap();
    assert_eq!(c.kv("api", "_").get_value("requests_max"), "2");
}
