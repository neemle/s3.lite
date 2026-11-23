//! Unit tests of the private serde helpers of the metrics types.

use std::collections::HashMap;
use super::*;

#[derive(serde::Serialize)]
struct Holder {
    #[serde(serialize_with = "sorted_opt")]
    map: Option<HashMap<String, u64>>,
}

#[test]
fn unset_optional_maps_are_written_as_null_when_asked_to() {
    assert_eq!(serde_json::to_string(&Holder { map: None }).unwrap(), r#"{"map":null}"#);
    let some = Holder { map: Some(HashMap::from([("b".to_string(), 2), ("a".to_string(), 1)])) };
    assert_eq!(serde_json::to_string(&some).unwrap(), r#"{"map":{"a":1,"b":2}}"#);
}
