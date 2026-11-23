//! serde adapter for Go `json.RawMessage` held as `Vec<u8>`: the bytes are emitted as embedded
//! JSON (or `null` when empty) and read back as the compact JSON bytes (`null` -> empty).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub fn serialize<S: Serializer>(value: &Vec<u8>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() {
        return serializer.serialize_none();
    }
    match serde_json::from_slice::<serde_json::Value>(value) {
        Ok(val) => val.serialize(serializer),
        Err(_) => serializer.serialize_none(),
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(Vec::new());
    }
    serde_json::to_vec(&value).map_err(serde::de::Error::custom)
}
