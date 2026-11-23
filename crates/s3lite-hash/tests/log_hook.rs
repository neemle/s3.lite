//! The log hook of the checksum encoder (installed by the root crate at start-up). A binary of its own: the
//! hook is process wide and write once.
use anyhow::anyhow;
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_MULTIPART, Checksum, checksum,
    set_log_if_hook,
};
use base64::Engine as _;
use std::sync::Mutex;

static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(err: anyhow::Error) {
    SEEN.lock().unwrap().push(err.to_string());
}

#[test]
fn unexpected_part_digest_lengths_reach_the_installed_hook_once() {
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, raw: vec![0; 4], encoded: "AAAAAA==".into(), want_parts: 1 };
    checksum.append_to(vec![], Some(&[1, 2, 3])); // before the hook: stderr fallback, nothing recorded
    assert!(SEEN.lock().unwrap().is_empty());

    assert!(set_log_if_hook(record), "the first installation wins");
    assert!(!set_log_if_hook(|_| {}), "a second one is refused");
    checksum.append_to(vec![], Some(&[1, 2, 3]));
    let seen = SEEN.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("Unexpected checksum length: 3"), "{}", seen[0]);
}
