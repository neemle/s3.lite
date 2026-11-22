//! PORT OF go-src/internal/config/crypto.go (175 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::Result;
use std::io::Read;
use s3lite_crypto::internal::kms;
// TODO(port): github.com/secure-io/sio-go (DARE stream cipher) has no mapping yet; assumed s3lite_sio
use s3lite_sio;







mod b64bytes {
    use base64::Engine as _;
    pub fn serialize<S: serde::Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let encoded = String::deserialize(deserializer)?;
        base64::engine::general_purpose::STANDARD.decode(encoded.as_bytes()).map_err(serde::de::Error::custom)
    }
}


#[cfg(test)]
mod tests;
