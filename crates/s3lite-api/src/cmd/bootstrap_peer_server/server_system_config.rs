use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::bootstrap_peer_server::binary_checksum::fmt_slice;

//go:generate msgp -file=$GOFILE

// ServerSystemConfig - captures information about server configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerSystemConfig {
    #[serde(rename = "NEndpoints")]
    pub n_endpoints: i64,
    #[serde(rename = "CmdLines")]
    pub cmd_lines: Vec<String>,
    #[serde(rename = "MinioEnv")]
    pub srv_env: HashMap<String, String>,
    #[serde(rename = "Checksum")]
    pub checksum: String,
}

impl ServerSystemConfig {
// Diff - returns error on first difference found in two configs.
    pub fn diff(&self, other: &ServerSystemConfig) -> Result<()> {
        if self.checksum != other.checksum {
            return Err(anyhow!("Expected s3.lite binary checksum: {}, seen: {}", self.checksum, other.checksum));
        }
        if self.n_endpoints != other.n_endpoints {
            return Err(anyhow!("Expected number of endpoints {}, seen {}", self.n_endpoints, other.n_endpoints));
        }
        for (index, cmd_line) in self.cmd_lines.iter().enumerate() {
            // A peer that sends fewer command lines than it has endpoints is a mismatch, not a reason to panic.
            let seen = other.cmd_lines.get(index).map_or("", String::as_str);
            if cmd_line != seen {
                return Err(anyhow!("Expected command line argument {}, seen {}", cmd_line, seen));
            }
        }
        if self.srv_env == other.srv_env {
            return Ok(());
        }
        Err(anyhow!("{}", self.env_difference(other)))
    }

/// The report of the differences in environment variables.
    fn env_difference(&self, other: &ServerSystemConfig) -> String {
        let mut missing: Vec<String> = Vec::new();
        let mut mismatching: Vec<String> = Vec::new();
        for (name, value) in self.srv_env.iter() {
            match other.srv_env.get(name) {
                None => missing.push(name.clone()),
                Some(other_value) if value != other_value => mismatching.push(name.clone()),
                Some(_) => {}
            }
        }
        let extra: Vec<String> = other.srv_env.keys().filter(|name| !self.srv_env.contains_key(*name)).cloned().collect();
        let mut message = String::from("Expected environment names and values across all servers to be same: ");
        for (kind, names) in [("Missing", &missing), ("Mismatching", &mismatching), ("Extra", &extra)] {
            if !names.is_empty() {
                message += &format!("{kind} environment values: {}. ", fmt_slice(names));
            }
        }
        message.trim().to_string()
    }
}
