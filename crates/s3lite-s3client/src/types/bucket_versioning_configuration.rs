use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// BucketVersioningConfiguration is the versioning configuration structure
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "VersioningConfiguration")]
pub struct BucketVersioningConfiguration {
    #[serde(rename = "Status", default)]
    pub status: String,
    #[serde(rename = "MfaDelete", default)]
    pub mfa_delete: String,
    // s3.lite extension - allows selective, prefix-level versioning exclusion.
    #[serde(rename = "ExcludedPrefixes", default)]
    pub excluded_prefixes: Vec<String>,
    #[serde(rename = "ExcludeFolders", default)]
    pub exclude_folders: bool,
}

impl BucketVersioningConfiguration {
/// Enabled returns true if bucket versioning is enabled
    pub fn enabled(&self) -> bool {
        self.status == "Enabled"
    }
}
