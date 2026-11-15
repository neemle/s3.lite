//! Panic paths: a callback or a holder of a config lock that panics must not poison the shared configuration state.
use crate::common::{clean, kvs, log_capture};
use s3lite_config::internal::config::{self, batch, browser, callhome, drive, heal, storageclass as sc};
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;

#[test]
fn a_panicking_log_hook_surfaces_to_the_caller_and_leaves_the_lookup_usable() {
    let log = log_capture();
    let _e = clean();
    let mut k = sc::DefaultKVS.clone();
    k.Set("inline_block", "256KiB");
    log.panic_next.store(true, Ordering::SeqCst);
    let r = catch_panic(|| sc::LookupConfig(&k, 8).map(|c| c.Standard.Parity));
    assert_eq!(r.unwrap_err(), "log hook failed for 256KiB");
    // the next lookup works and logs again
    let n = log.lines.lock().len();
    let c = sc::LookupConfig(&k, 8).unwrap();
    assert_eq!(c.Standard.Parity, 4, "8 drives default to 4 parity");
    assert_eq!(log.lines.lock().len(), n + 1);
}

#[test]
fn panics_while_holding_a_config_lock_do_not_poison_it() {
    let _e = clean();
    macro_rules! check {
        ($lock:expr, $then:expr) => {{
            let r = catch_panic(|| {
                let _g = $lock.write();
                panic!("holder failed");
            });
            assert_eq!(r.unwrap_err(), "holder failed");
            $then
        }};
    }
    let mut b = batch::Config::default();
    check!(batch::configMu, assert_eq!(b.Clone().ReplicationWait(), std::time::Duration::ZERO));
    let mut br = browser::Config::default();
    check!(browser::configLock, {
        br.Update(browser::Config { HSTSSeconds: 3, ..Default::default() });
        assert_eq!(br.GetHSTSSeconds(), 3);
    });
    let c = callhome::Config::default();
    check!(callhome::configLock, assert!(!c.Enabled()));
    let mut d = drive::Config::default();
    check!(drive::configLk, {
        d.Update(drive::Config { MaxTimeout: std::time::Duration::from_secs(5) }).unwrap();
        assert_eq!(d.GetMaxTimeout(), std::time::Duration::from_secs(5));
    });
    let mut h = heal::Config::default();
    check!(heal::configMutex, {
        h.Update(heal::Config { Bitrot: "on".into(), ..Default::default() });
        assert_eq!(h.BitrotScanCycle(), 0);
    });
    let s = sc::Config::default();
    check!(sc::ConfigLock, assert_eq!(s.GetParityForSC(""), -1));
    let mut site = config::Site::default();
    check!(config::siteLK, {
        site.Update(config::Site { name: "n".into(), region: "r".into() });
        assert_eq!(site.Name(), "n");
    });
    b.Update(batch::Config::default());
}

#[test]
fn registry_lock_holders_that_panic_leave_the_registry_readable() {
    let _e = clean();
    let r = catch_panic(|| {
        let _g = config::DefaultKVS.write();
        panic!("registry writer failed");
    });
    assert_eq!(r.unwrap_err(), "registry writer failed");
    assert!(config::DefaultKVS.read().contains_key("api"));
    let r = catch_panic(|| {
        let _g = config::HelpSubSysMap.write();
        panic!("help writer failed");
    });
    assert!(r.is_err());
    let c = config::New();
    assert_eq!(c.kv("api", "_").Get("requests_max"), "0");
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
    let mut c = config::New();
    let before = c.Clone();
    let r = catch_panic(|| c.ReadConfig(&mut Boom));
    assert_eq!(r.unwrap_err(), "reader failed");
    assert_eq!(c, before, "the config is unchanged after the failed read");
    c.ReadConfig(&mut "api requests_max=2\n".as_bytes()).unwrap();
    assert_eq!(c.kv("api", "_").Get("requests_max"), "2");
}
