//! PORT OF go-src/cmd/format-meta.go (52 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// Format related consts
// Format config file carries backend format specific details.
pub const FORMAT_CONFIG_FILE: &str = "format.json";

// Version of the formatMetaV1
pub const FORMAT_META_VERSION_V1: &str = "1";

// format.json currently has the format:
// {
//   "version": "1",
//   "format": "XXXXX",
//   "XXXXX": {
//
//   }
// }
// Here "XXXXX" depends on the backend, currently we have "fs" and "xl" implementations.
// formatMetaV1 should be inherited by backend format structs. Please look at format-fs.go
// and format-xl.go for details.

// Ideally we will never have a situation where we will have to change the
// fields of this struct and deal with related migration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatMetaV1")]
pub struct FormatMetaV1 {
    // Version of the format config.
    #[serde(rename = "version", default)]
    pub version: String,
    // Format indicates the backend format type, supports two values 'xl' and 'fs'.
    #[serde(rename = "format", default)]
    pub format: String,
    // ID is the identifier for the s3.lite deployment
    #[serde(rename = "id", default)]
    pub id: String,
}
