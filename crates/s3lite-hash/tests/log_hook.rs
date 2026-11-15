//! The log hook of the checksum encoder (installed by the root crate at start-up). A binary of its own: the
//! hook is process wide and write once.
use s3lite_hash::internal::hash::*;
use std::sync::Mutex;

static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(err: anyhow::Error) {
    SEEN.lock().unwrap().push(err.to_string());
}

#[test]
fn unexpected_part_digest_lengths_reach_the_installed_hook_once() {
    let mut c = Checksum { Type: ChecksumCRC32 | ChecksumMultipart | ChecksumIncludesMultipart, Raw: vec![0; 4], Encoded: "AAAAAA==".into(), WantParts: 1 };
    c.AppendTo(vec![], Some(&[1, 2, 3])); // before the hook: stderr fallback, nothing recorded
    assert!(SEEN.lock().unwrap().is_empty());

    assert!(SetLogIfHook(record), "the first installation wins");
    assert!(!SetLogIfHook(|_| {}), "a second one is refused");
    c.AppendTo(vec![], Some(&[1, 2, 3]));
    let seen = SEEN.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("Unexpected checksum length: 3"), "{}", seen[0]);
}
