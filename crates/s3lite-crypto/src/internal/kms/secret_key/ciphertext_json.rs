use super::b64vec;
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename = "ciphertextJSON")]
pub(super) struct CiphertextJSON {
    #[serde(rename = "aead", default)]
    pub(super) algorithm: String,
    #[serde(rename = "id", default)]
    pub(super) id: String,
    #[serde(rename = "iv", default, deserialize_with = "b64vec::deserialize")]
    pub(super) iv: Vec<u8>,
    #[serde(rename = "nonce", default, deserialize_with = "b64vec::deserialize")]
    pub(super) nonce: Vec<u8>,
    #[serde(rename = "bytes", default, deserialize_with = "b64vec::deserialize")]
    pub(super) bytes: Vec<u8>,
}
