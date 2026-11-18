//! Differential tests of the pkg shims (DOS-83 shim fidelity audit). The kernel parts (wildcard, net, ellipses,
//! mimedb, xtime, env) moved to crates/s3lite-kernel/tests/it/go_diff.rs, the LDAP ones to crates/s3lite-ldap/tests/it/go_diff.rs.
//!
//! The fixtures under tests/fixtures/go_pkgdiff/ are produced by small Go programs that import the REAL module
//! (pkg/ v3.16.1, the version pinned by go-src/go.mod) and print the results for a fixed
//! (seeded) set of inputs; the Rust shims must give the same answers.
use serde_json::Value;

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn report(what: &str, bad: Vec<String>) {
    assert!(bad.is_empty(), "{}: {} mismatches vs Go, first ones:\n{}", what, bad.len(), bad.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn reedsolomon_parity_matches_klauspost() {
    use sha2::{Digest, Sha256};
    use s3lite_erasure::cmd::ShardCoder;
    let fx = fixture(include_str!("fixtures/go_pkgdiff/reedsolomon.json"));
    let mut bad = Vec::new();
    for r in fx.as_array().unwrap() {
        let (k, m, n) = (r["k"].as_u64().unwrap() as usize, r["m"].as_u64().unwrap() as usize, r["n"].as_u64().unwrap() as usize);
        let mut x = r["seed"].as_u64().unwrap() as u32;
        let data: Vec<u8> = (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let enc = ShardCoder::new(k, m).unwrap();
        let mut shards = enc.split(&data).unwrap();
        if shards[0].len() as u64 != r["shard"].as_u64().unwrap() {
            bad.push(format!("k={} m={} n={}: shard size rust {} go {}", k, m, n, shards[0].len(), r["shard"]));
            continue;
        }
        enc.encode(&mut shards).unwrap();
        let par: Vec<String> = shards[k..]
            .iter()
            .map(|s| format!("{}:{}", hex::encode(&Sha256::digest(s)[..8]), hex::encode(&s[..s.len().min(8)])))
            .collect();
        let want: Vec<String> = r["par"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        if par != want {
            bad.push(format!("k={} m={} n={}: parity differs from klauspost/reedsolomon", k, m, n));
        }
        // dropping the first min(m,k) data shards and reconstructing must give the original back
        let orig = shards.clone();
        for i in 0..m.min(k) {
            shards[i] = Vec::new();
        }
        enc.reconstruct(&mut shards).unwrap();
        if shards != orig {
            bad.push(format!("k={} m={} n={}: reconstruct mismatch", k, m, n));
        }
    }
    report("reedsolomon", bad);
}
