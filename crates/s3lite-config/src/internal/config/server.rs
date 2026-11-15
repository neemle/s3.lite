//! PORT OF go-src/internal/config/server.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// anonymous `FTP struct` in Opts
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OptsFTP {
    #[serde(rename = "address", default)]
    pub Address: String,
    #[serde(rename = "passive-port-range", default)]
    pub PassivePortRange: String,
}

/// anonymous `SFTP struct` in Opts
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OptsSFTP {
    #[serde(rename = "address", default)]
    pub Address: String,
    #[serde(rename = "ssh-private-key", default)]
    pub SSHPrivateKey: String,
}

/// Opts holds s3.lite configuration options
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Opts {
    #[serde(rename = "ftp", default)]
    pub FTP: OptsFTP,
    #[serde(rename = "sftp", default)]
    pub SFTP: OptsSFTP,
}

/// ServerConfigVersion struct is used to extract the version
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigVersion {
    #[serde(rename = "version", default)]
    pub Version: String,
}

/// ServerConfigCommon struct for server config common options
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigCommon {
    #[serde(rename = "rootUser", default)]
    pub RootUser: String,
    #[serde(rename = "rootPassword", default)]
    pub RootPwd: String,
    #[serde(rename = "address", default)]
    pub Addr: String,
    #[serde(rename = "console-address", default)]
    pub ConsoleAddr: String,
    #[serde(rename = "certs-dir", default)]
    pub CertsDir: String,
    #[serde(rename = "options", default)]
    pub Options: Opts,
}

/// ServerConfigV1 represents a s3.lite configuration file v1
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigV1 {
    #[serde(flatten)]
    pub ServerConfigVersion: ServerConfigVersion,
    #[serde(flatten)]
    pub ServerConfigCommon: ServerConfigCommon,
    #[serde(rename = "pools", default)]
    pub Pools: Vec<Vec<String>>,
}

/// anonymous element struct of ServerConfig.Pools
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfigPool {
    #[serde(rename = "args", default)]
    pub Args: Vec<String>,
    #[serde(rename = "set-drive-count", default)]
    pub SetDriveCount: u64,
}

/// ServerConfig represents a s3.lite configuration file
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(flatten)]
    pub ServerConfigVersion: ServerConfigVersion,
    #[serde(flatten)]
    pub ServerConfigCommon: ServerConfigCommon,
    #[serde(rename = "pools", default)]
    pub Pools: Vec<ServerConfigPool>,
}
