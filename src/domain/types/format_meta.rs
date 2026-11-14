//! PORT OF go-src/cmd/format-meta.go (52 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Format related consts
// Format config file carries backend format specific details.
pub const formatConfigFile: &str = "format.json";

// Version of the formatMetaV1
pub const formatMetaVersionV1: &str = "1";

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
pub struct formatMetaV1 {
    // Version of the format config.
    #[serde(rename = "version", default)]
    pub Version: String,
    // Format indicates the backend format type, supports two values 'xl' and 'fs'.
    #[serde(rename = "format", default)]
    pub Format: String,
    // ID is the identifier for the s3.lite deployment
    #[serde(rename = "id", default)]
    pub ID: String,
}
