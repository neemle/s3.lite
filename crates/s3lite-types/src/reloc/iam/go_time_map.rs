use s3lite_time::timestamp::Timestamp;
use std::collections::HashMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize)]
struct GoTimestamp(#[serde(with = "s3lite_time::go_json")] Timestamp);

pub fn serialize<S: Serializer>(map: &HashMap<String, Timestamp>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    let mut sorted: Vec<(&String, &Timestamp)> = map.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(right.0)); // encoding/json sorts map keys
    serializer.collect_map(sorted.into_iter().map(|(key, value)| (key, GoTimestamp(*value))))
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<HashMap<String, Timestamp>, D::Error> {
    Option::<HashMap<String, GoTimestamp>>::deserialize(deserializer)
        .map(|map| map.unwrap_or_default().into_iter().map(|(key, value)| (key, value.0)).collect())
}
