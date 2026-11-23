use s3lite_api::internal::config as iamcfg;
use serde::{Deserialize, Serialize};
use s3lite_api::internal::{crypto, kms};
use std::collections::HashMap;
use std::path::PathBuf;

mod b64 {
    use base64::Engine as _;
    pub fn ser<S: serde::Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }
    pub fn de<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let encoded = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
        base64::engine::general_purpose::STANDARD.decode(encoded.as_bytes()).map_err(serde::de::Error::custom)
    }
}
