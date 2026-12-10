use crate::prelude::*;
use crate::cmd::bootstrap_peer_server::binary_checksum::fmt_slice;

// ServerSystemConfig - captures information about server configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerSystemConfig {
    #[serde(rename = "NEndpoints")]
    pub n_endpoints: i64,
    #[serde(rename = "CmdLines")]
    pub cmd_lines: Vec<String>,
    #[serde(rename = "S3liteEnv", default)]
    pub srv_env: HashMap<String, String>,
    #[serde(rename = "Checksum")]
    pub checksum: String,
}

/// The entry of the compared environment that carries the system directory.
pub(super) const SYSTEM_VOLUME_ENTRY: &str = "S3LITE_SYSTEM_VOLUME";

/// The entries of the compared environment that decide what the drives hold: the system volume, the prefix of internal metadata
/// keys and the profile. A node that differs in one of them cannot share a cluster with the other, whatever else the peers say.
pub(super) const DISK_SETTINGS: [&str; 3] = [
    SYSTEM_VOLUME_ENTRY,
    s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX,
    s3lite_kernel::domain::kernel::vendor::ENV_VENDOR_COMPAT,
];

/// A peer whose settings of the disk format differ from ours (see [`DISK_SETTINGS`]): not a configuration to wait out, so the
/// start-up check refuses to go on when it sees one, however many other peers match.
#[derive(Debug, thiserror::Error)]
#[error("Expected the same settings of the disk format across all servers ({0}); a node that differs cannot join the cluster")]
pub(crate) struct DiskSettingMismatch(String);

impl ServerSystemConfig {
/// The disk settings the two reports do not share, named; none when they agree (also when neither carries them).
    fn disk_setting_mismatch(&self, other: &ServerSystemConfig) -> Option<DiskSettingMismatch> {
        let differing: Vec<String> = DISK_SETTINGS.iter().filter(|name| self.srv_env.get(**name) != other.srv_env.get(**name)).map(|name| name.to_string()).collect();
        (!differing.is_empty()).then(|| DiskSettingMismatch(fmt_slice(&differing)))
    }

// Diff - returns error on first difference found in two configs.
    pub fn diff(&self, other: &ServerSystemConfig) -> Result<()> {
        if let Some(mismatch) = self.disk_setting_mismatch(other) {
            return Err(mismatch.into());
        }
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
