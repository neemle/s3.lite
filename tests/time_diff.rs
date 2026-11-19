//! Go zero time in the structs that derive Default (DOS-83, spec node "Go zero time semantics (DOS-83)").
//!
//! The Go `time.Time` table (`go_time_native`) lives in crates/s3lite-s3select/tests.
use s3lite_time::Timestamp;

// ---- structs that derive Default carry Go's zero time, not the Unix epoch ----

const GO_ZERO_MSGP: &str = "c70c05fffffff1886e090000000000";
const EPOCH_MSGP: &str = "c70c05000000000000000000000000";
const GO_ZERO_JSON: &str = "0001-01-01T00:00:00Z";

fn json_times(value: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match value {
        serde_json::Value::Object(object) => object.iter().for_each(|(k, x)| match x {
            serde_json::Value::String(text) if text.len() >= 20 && text.as_bytes()[4] == b'-' && text.as_bytes()[10] == b'T' => out.push((k.clone(), text.clone())),
            _ => json_times(x, out),
        }),
        serde_json::Value::Array(array) => array.iter().for_each(|x| json_times(x, out)),
        _ => {}
    }
}

#[test]
fn default_object_info_and_file_info_are_go_zero() {
    use s3lite_types::cmd::{FileInfo, ObjectInfo};
    let oi = ObjectInfo::default();
    assert!(oi.mod_time.is_zero() && oi.successor_mod_time.is_zero() && oi.restore_expires.is_zero() && oi.expires.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&oi).unwrap(), &mut times);
    assert!(!times.is_empty());
    for (k, value) in &times {
        assert_eq!(value, GO_ZERO_JSON, "ObjectInfo.{}", k);
    }
    let file_info = FileInfo::default();
    assert!(file_info.mod_time.is_zero() && file_info.successor_mod_time.is_zero());
    let encoded = hex::encode(file_info.marshal_msg(Vec::new()).unwrap());
    assert!(encoded.contains(GO_ZERO_MSGP) && !encoded.contains(EPOCH_MSGP), "FileInfo zero msgp: {}", encoded);
    // a FileInfo that really is at the epoch keeps it
    let mut test_file_info = FileInfo::default();
    test_file_info.mod_time = Timestamp::from_secs_nanos(0, 0);
    let encoded = hex::encode(test_file_info.marshal_msg(Vec::new()).unwrap());
    assert!(encoded.contains(EPOCH_MSGP), "{}", encoded);
    let mut back = FileInfo::default();
    back.unmarshal_msg(&hex::decode(&encoded).unwrap()).unwrap();
    assert!(!back.mod_time.is_zero());
    assert_eq!(back.mod_time.unix(), 0);
}

#[test]
fn default_credentials_and_rebalance_info_are_go_zero() {
    use s3lite_api::cmd::RebalanceInfo;
    use s3lite_api::domain::auth::auth::Credentials;
    let credentials = Credentials::default();
    assert!(credentials.expiration.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&credentials).unwrap(), &mut times);
    assert_eq!(times, vec![("expiration".to_string(), GO_ZERO_JSON.to_string())]);
    let rebalance_info = RebalanceInfo::default();
    assert!(rebalance_info.start_time.is_zero() && rebalance_info.end_time.is_zero());
    let mut times = Vec::new();
    json_times(&serde_json::to_value(&rebalance_info).unwrap(), &mut times);
    assert_eq!(times.len(), 2);
    assert!(times.iter().all(|(_, value)| value == GO_ZERO_JSON));
    let encoded = hex::encode(rebalance_info.marshal_msg(Vec::new()).unwrap());
    assert_eq!(encoded.matches(GO_ZERO_MSGP).count(), 2, "{}", encoded);
}
