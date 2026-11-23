//! PORT OF go-src/internal/config/server.go (62 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};
use base64::Engine as _;

/// ServerConfigVersion struct is used to extract the version
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigVersion {
    #[serde(rename = "version", default)]
    pub version: String,
}

/// ServerConfigCommon struct for server config common options
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigCommon {
    #[serde(rename = "rootUser", default)]
    pub root_user: String,
    #[serde(rename = "rootPassword", default)]
    pub root_pwd: String,
    #[serde(rename = "address", default)]
    pub addr: String,
    #[serde(rename = "certs-dir", default)]
    pub certs_dir: String,
}

/// ServerConfigV1 represents a s3.lite configuration file v1
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigV1 {
    #[serde(flatten)]
    pub server_config_version: ServerConfigVersion,
    #[serde(flatten)]
    pub server_config_common: ServerConfigCommon,
    #[serde(rename = "pools", default)]
    pub pools: Vec<Vec<String>>,
}

/// anonymous element struct of ServerConfig.Pools
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigPool {
    #[serde(rename = "args", default)]
    pub args: Vec<String>,
    #[serde(rename = "set-drive-count", default)]
    pub set_drive_count: u64,
}

/// ServerConfig represents a s3.lite configuration file
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(flatten)]
    pub server_config_version: ServerConfigVersion,
    #[serde(flatten)]
    pub server_config_common: ServerConfigCommon,
    #[serde(rename = "pools", default)]
    pub pools: Vec<ServerConfigPool>,
}
