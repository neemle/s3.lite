//! TEMPORARY, probe branch only: deterministic reproduction of the unlocked storage class test.
use crate::common::{clean, env_with};
use s3lite_config::internal::config::{self, storageclass as sc};
use std::sync::mpsc;
use std::time::Duration;

fn standard_after_migration(locked: bool) -> String {
    let _e = locked.then(clean);
    let mut kvs = sc::DEFAULT_KVS.clone();
    kvs.set("standard", "EC:2");
    let cfg = sc::lookup_config(&kvs, 8).unwrap();
    let mut server_config = config::Config::default();
    sc::set_storage_class(&mut server_config, &cfg);
    server_config.kv("storage_class", "_").get_value("standard")
}

/// While a sibling holds `EC:4` in the environment, run `body` on another thread.
fn beside_a_sibling_override(body: fn() -> String) -> String {
    let (ready, started) = mpsc::channel();
    let sibling = std::thread::spawn(move || {
        let _e = env_with(&[("S3LITE_STORAGE_CLASS_STANDARD", "EC:4")]);
        ready.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(500));
    });
    started.recv().unwrap();
    let seen = std::thread::spawn(body).join().unwrap();
    sibling.join().unwrap();
    seen
}

#[test]
fn the_unlocked_shape_reads_the_override_of_a_sibling() {
    assert_eq!(beside_a_sibling_override(|| standard_after_migration(false)), "EC:4");
}

#[test]
fn the_locked_shape_waits_for_the_sibling_and_reads_its_own_value() {
    assert_eq!(beside_a_sibling_override(|| standard_after_migration(true)), "EC:2");
}
