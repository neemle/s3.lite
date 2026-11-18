//! encoding/gob wire compatibility with the Go peer REST handlers (DOS-83): the speed tests: object / drive / net /
//! site speedtests, the replication MRF stream and the profiling data of a mixed Go / Rust cluster.
//! tests/fixtures/go_oracle/gob_vectors.json was written by Go's encoding/gob (generator: gob_gen/main.go).
use serde_json::Value;
use s3lite_api::cmd::SpeedTestResult;
use s3lite_admin_types::{DriveSpeedTestResult, NetperfNodeResult, ReplicationMRF, SiteNetPerfNodeResult};
use s3lite_rpc_client::gob;
use std::collections::HashMap;

const VECTORS: &str = include_str!("fixtures/go_oracle/gob_vectors.json");

fn vector(name: &str) -> (Vec<u8>, Value) {
    let all: Value = serde_json::from_str(VECTORS).unwrap();
    let hex = all[name]["hex"].as_str().unwrap();
    let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect();
    (bytes, all[name]["json"].clone())
}

// Go's omitempty / nil slice / zero value differences are not under test: drop empty members before comparing.
fn canon(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, v)| (k.to_lowercase(), canon(v))).filter(|(_, v)| !v.is_null()).collect())
        }
        Value::Array(a) if a.is_empty() => Value::Null,
        Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
        Value::String(s) if s.is_empty() => Value::Null,
        Value::Number(n) if n.as_f64() == Some(0.0) => Value::Null,
        o => o.clone(),
    }
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> T {
    gob::new_decoder(std::io::Cursor::new(bytes.to_vec())).decode_value::<T>().unwrap()
}

fn check<T: serde::Serialize + serde::de::DeserializeOwned>(name: &str) -> T {
    let (bytes, go) = vector(name);
    let v: T = decode(&bytes);
    assert_eq!(canon(&serde_json::to_value(&v).unwrap()), canon(&go), "{name} decoded from Go bytes");
    v
}

#[test]
fn rust_reads_what_go_writes() {
    check::<DriveSpeedTestResult>("drive");
    check::<SpeedTestResult>("speed");
    check::<NetperfNodeResult>("net");
    check::<SiteNetPerfNodeResult>("site");
    check::<ReplicationMRF>("mrf");
    let prof: HashMap<String, Vec<u8>> = decode(&vector("prof").0);
    assert_eq!(prof["cpu.pprof"], b"abc\x00\xff".to_vec());
    assert!(prof["heap"].is_empty());
}

fn encode<T: serde::Serialize>(values: &[&T]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut enc = gob::new_encoder(&mut out);
    for v in values {
        enc.encode_value(*v).unwrap();
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

/// Rust -> Rust round trip of every type; the bytes are also written to .check/perf/rust_gob.json for the Go side
/// (`.check/perf/gobgo/run.sh check rust_gob.json` decodes them with encoding/gob).
#[test]
fn rust_gob_round_trips_and_is_dumped_for_go() {
    let drive = check::<DriveSpeedTestResult>("drive");
    let speed = check::<SpeedTestResult>("speed");
    let net = check::<NetperfNodeResult>("net");
    let site = check::<SiteNetPerfNodeResult>("site");
    let mrf = check::<ReplicationMRF>("mrf");
    let prof: HashMap<String, Vec<u8>> = decode(&vector("prof").0);
    let dump = serde_json::json!({
        "drive": hex(&encode(&[&drive])), "speed": hex(&encode(&[&speed])), "net": hex(&encode(&[&net])),
        "site": hex(&encode(&[&site])), "mrf": hex(&encode(&[&mrf])), "prof": hex(&encode(&[&prof])),
    });
    let _ = std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/.check/perf/rust_gob.json"), dump.to_string());
    let again: DriveSpeedTestResult = decode(&encode(&[&drive]));
    assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&drive).unwrap());
    let again: SpeedTestResult = decode(&encode(&[&speed]));
    assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&speed).unwrap());
    // one encoder, several values (the MRF stream): the type is defined once, every value decodes
    let two = encode(&[&mrf, &mrf]);
    let mut dec = gob::new_decoder(std::io::Cursor::new(two));
    assert_eq!(dec.decode_value::<ReplicationMRF>().unwrap(), mrf);
    assert_eq!(dec.decode_value::<ReplicationMRF>().unwrap(), mrf);
    assert!(dec.decode_value::<ReplicationMRF>().is_err());
}
