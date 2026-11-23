use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_kernel::domain::kernel::headerkey::canonical_mime_key;
use serde::{Deserialize, Deserializer, Serializer};
use std::collections::{BTreeMap, HashMap};

pub fn serialize<S: Serializer>(headers: &HeaderMap, serializer: S) -> Result<S::Ok, S::Error> {
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for name in headers.keys() {
        let values = headers.get_all(name).iter().map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        grouped.entry(canonical_mime_key(name.as_str())).or_default().extend(values);
    }
    serializer.collect_map(grouped)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HeaderMap, D::Error> {
    let raw = Option::<HashMap<String, Option<Vec<String>>>>::deserialize(deserializer)?.unwrap_or_default();
    let mut headers = HeaderMap::new();
    for (name, values) in raw {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(serde::de::Error::custom)?;
        for value in values.unwrap_or_default() {
            headers.append(name.clone(), HeaderValue::from_bytes(value.as_bytes()).map_err(serde::de::Error::custom)?);
        }
    }
    Ok(headers)
}
