//! Differential tests of the pkg shims (DOS-83 shim fidelity audit). The kernel parts (wildcard, net, ellipses,
//! mimedb, xtime, env) moved to crates/s3lite-kernel/tests/it/reference_diff.rs, the LDAP ones to crates/s3lite-ldap/tests/it/reference_diff.rs.
//!
//! The fixtures under tests/fixtures/reference_pkgdiff/ are produced by small reference programs that import the REAL module
//! and print the results for a fixed (seeded) set of inputs; the Rust shims must give the same answers.
use serde_json::Value;

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs the reference, first ones:\n{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

fn pseudo_random_data(seed: u32, len: usize) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn parity_digests(parity_shards: &[Vec<u8>]) -> Vec<String> {
    use sha2::{Digest, Sha256};
    parity_shards
        .iter()
        .map(|shard| format!("{}:{}", hex::encode(&Sha256::digest(shard)[..8]), hex::encode(&shard[..shard.len().min(8)])))
        .collect()
}

fn expected_parity(case: &Value) -> Vec<String> {
    case["par"].as_array().unwrap().iter().map(|shard_hex| shard_hex.as_str().unwrap().to_string()).collect()
}

fn check_reedsolomon_case(case: &Value, bad: &mut Vec<String>) {
    use s3lite_ctx::Ctx;
    use s3lite_erasure::cmd::new_erasure;
    let (k, parity, n) = (case["k"].as_u64().unwrap() as usize, case["m"].as_u64().unwrap() as usize, case["n"].as_u64().unwrap() as usize);
    let data = pseudo_random_data(case["seed"].as_u64().unwrap() as u32, n);
    let ctx = Ctx::background();
    let enc = new_erasure(&ctx, k, parity, 1 << 30).unwrap();
    let mut shards = enc.encode_data(&ctx, &data).unwrap();
    if shards[0].len() as u64 != case["shard"].as_u64().unwrap() {
        bad.push(format!("k={} m={} n={}: shard size rust {} go {}", k, parity, n, shards[0].len(), case["shard"]));
        return;
    }
    if parity_digests(&shards[k..]) != expected_parity(case) {
        bad.push(format!("k={} m={} n={}: parity differs from klauspost/reedsolomon", k, parity, n));
    }
    // dropping the first min(m,k) data shards and reconstructing must give the original back
    let orig = shards.clone();
    for shard in shards.iter_mut().take(parity.min(k)) {
        *shard = Vec::new();
    }
    enc.decode_data_and_parity_blocks(&ctx, &mut shards).unwrap();
    if shards != orig {
        bad.push(format!("k={} m={} n={}: reconstruct mismatch", k, parity, n));
    }
}

#[test]
fn reedsolomon_parity_matches_klauspost() {
    let fx = fixture(include_str!("fixtures/reference_pkgdiff/reedsolomon.json"));
    let mut bad = Vec::new();
    for case in fx.as_array().unwrap() {
        check_reedsolomon_case(case, &mut bad);
    }
    report("reedsolomon", bad);
}
