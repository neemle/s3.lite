//! Go zero time in the structs that derive Default (DOS-83, spec node "Go zero time semantics (DOS-83)").
//!
//! The Go `time.Time` table (`go_time_diff`) lives with the Go layout engine in crates/s3lite-s3select/tests.
use s3lite_time::Timestamp;

// ---- structs that derive Default carry Go's zero time, not the Unix epoch ----

const GO_ZERO_MSGP: &str = "c70c05fffffff1886e090000000000";
const EPOCH_MSGP: &str = "c70c05000000000000000000000000";
const GO_ZERO_JSON: &str = "0001-01-01T00:00:00Z";

fn json_times(v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(m) => m.iter().for_each(|(k, x)| match x {
            serde_json::Value::String(s) if s.len() >= 20 && s.as_bytes()[4] == b'-' && s.as_bytes()[10] == b'T' => out.push((k.clone(), s.clone())),
            _ => json_times(x, out),
        }),
        serde_json::Value::Array(a) => a.iter().for_each(|x| json_times(x, out)),
        _ => {}
    }
}

#[test]
fn default_object_info_and_file_info_are_go_zero() {
    use s3lite_types::cmd::{FileInfo, ObjectInfo};
    let oi = ObjectInfo::default();
    assert!(oi.ModTime.is_zero() && oi.SuccessorModTime.is_zero() && oi.RestoreExpires.is_zero() && oi.Expires.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&oi).unwrap(), &mut times);
    assert!(!times.is_empty());
    for (k, v) in &times {
        assert_eq!(v, GO_ZERO_JSON, "ObjectInfo.{}", k);
    }
    let fi = FileInfo::default();
    assert!(fi.ModTime.is_zero() && fi.SuccessorModTime.is_zero());
    let b = hex::encode(fi.MarshalMsg(Vec::new()).unwrap());
    assert!(b.contains(GO_ZERO_MSGP) && !b.contains(EPOCH_MSGP), "FileInfo zero msgp: {}", b);
    // a FileInfo that really is at the epoch keeps it
    let mut e = FileInfo::default();
    e.ModTime = Timestamp::from_secs_nanos(0, 0);
    let b = hex::encode(e.MarshalMsg(Vec::new()).unwrap());
    assert!(b.contains(EPOCH_MSGP), "{}", b);
    let mut back = FileInfo::default();
    back.UnmarshalMsg(&hex::decode(&b).unwrap()).unwrap();
    assert!(!back.ModTime.is_zero());
    assert_eq!(back.ModTime.unix(), 0);
}

#[test]
fn default_credentials_and_rebalance_info_are_go_zero() {
    use s3lite_api::cmd::rebalanceInfo;
    use s3lite_api::domain::auth::auth::Credentials;
    let c = Credentials::default();
    assert!(c.Expiration.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&c).unwrap(), &mut times);
    assert_eq!(times, vec![("expiration".to_string(), GO_ZERO_JSON.to_string())]);
    let r = rebalanceInfo::default();
    assert!(r.StartTime.is_zero() && r.EndTime.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&r).unwrap(), &mut times);
    assert_eq!(times.len(), 2);
    assert!(times.iter().all(|(_, v)| v == GO_ZERO_JSON));
    let b = hex::encode(r.MarshalMsg(Vec::new()).unwrap());
    assert_eq!(b.matches(GO_ZERO_MSGP).count(), 2, "{}", b);
}
