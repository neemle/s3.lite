//! PORT OF go-src/internal/bucket/versioning/versioning.go (167 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::versioning::{error, versioning};
use crate::domain::bucket_rules::versioning::error::{err_clone, errorf};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

use crate::pkg::wildcard;

/// State - enabled/disabled/suspended states
/// for multifactor and status of versioning.
pub(crate) type State = String;

// Various supported states
pub const ENABLED: &str = "Enabled";
// Disabled  State = "Disabled" only used by MFA Delete not supported yet.
pub const SUSPENDED: &str = "Suspended";

/// ExcludedPrefix - holds individual prefixes excluded from being versioned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExcludedPrefix {
    #[serde(rename = "Prefix", default)]
    pub prefix: String,
}

/// Versioning - Configuration for bucket versioning.
// XMLName `xml:"VersioningConfiguration"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "VersioningConfiguration")]
pub struct Versioning {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    // MFADelete State    `xml:"MFADelete,omitempty"` // not supported yet.
    #[serde(rename = "Status", default, skip_serializing_if = "String::is_empty")]
    pub status: State,
    // s3.lite extension - allows selective, prefix-level versioning exclusion.
    // Requires versioning to be enabled
    #[serde(rename = "ExcludedPrefixes", default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_prefixes: Vec<ExcludedPrefix>,
    #[serde(rename = "ExcludeFolders", default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude_folders: bool,
}

impl Versioning {
    /// Validate - validates the versioning configuration
    pub fn ensure_valid(&self) -> Result<()> {
        let versioning = self;
        // Not supported yet
        // switch v.MFADelete {
        // case Enabled, Disabled:
        // default:
        // 	return Errorf("unsupported MFADelete state %s", v.MFADelete)
        // }
        match versioning.status.as_str() {
            ENABLED => {
                const MAX_EXCLUDED_PREFIXES: usize = 10;
                if versioning.excluded_prefixes.len() > MAX_EXCLUDED_PREFIXES {
                    return Err(err_clone(&VersioningError::TooManyExcludedPrefixes));
                }
            }
            SUSPENDED => {
                if versioning.excluded_prefixes.len() > 0 {
                    return Err(err_clone(&VersioningError::ExcludedPrefixNotSupported));
                }
            }
            _ => {
                return Err(errorf(format!("unsupported Versioning status {}", versioning.status)));
            }
        }
        Ok(())
    }

    /// Enabled - returns true if versioning is enabled
    pub fn enabled(&self) -> bool {
        self.status == ENABLED
    }

    /// Versioned returns if 'prefix' has versioning enabled or suspended.
    pub fn versioned(&self, prefix: &str) -> bool {
        self.prefix_enabled(prefix) || self.prefix_suspended(prefix)
    }

    /// PrefixEnabled - returns true if versioning is enabled at the bucket and given
    /// prefix, false otherwise.
    pub fn prefix_enabled(&self, prefix: &str) -> bool {
        let versioning = self;
        if versioning.status != ENABLED {
            return false;
        }

        if prefix == "" {
            return true;
        }
        if versioning.exclude_folders && prefix.ends_with('/') {
            return false;
        }

        for sprefix in versioning.excluded_prefixes.iter() {
            // Note: all excluded prefix patterns end with `/` (See Validate)
            let mut sp = sprefix.prefix.clone();
            sp.push_str("*");

            let matched = wildcard::match_simple(&sp, prefix);
            if matched {
                return false;
            }
        }
        true
    }

    /// Suspended - returns true if versioning is suspended
    pub fn suspended(&self) -> bool {
        self.status == SUSPENDED
    }

    /// PrefixSuspended - returns true if versioning is suspended at the bucket level
    /// or suspended on the given prefix.
    pub fn prefix_suspended(&self, prefix: &str) -> bool {
        let versioning = self;
        if versioning.status == SUSPENDED {
            return true;
        }
        if versioning.status != ENABLED || prefix == "" {
            return false;
        }
        if versioning.exclude_folders && prefix.ends_with('/') {
            return true;
        }

        // Note: all excluded prefix patterns end with `/` (See Validate)
        versioning.excluded_prefixes
            .iter()
            .any(|sprefix| wildcard::match_simple(&format!("{}*", sprefix.prefix), prefix))
    }

    /// PrefixesExcluded returns true if v contains one or more excluded object
    /// prefixes or if ExcludeFolders is true.
    pub fn prefixes_excluded(&self) -> bool {
        self.excluded_prefixes.len() > 0 || self.exclude_folders
    }
}

/// ParseConfig - parses data in given reader to VersioningConfiguration.
pub fn parse_config(reader: &mut dyn std::io::Read) -> Result<Versioning> {
    let mut buffer = String::new();
    reader.read_to_string(&mut buffer)?;
    let versioning: Versioning = quick_xml::de::from_str(&buffer)?;
    versioning.ensure_valid()?;
    Ok(versioning)
}

// Failures of a versioning configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum VersioningError {
    #[error("excluded prefixes extension supported only when versioning is enabled")]
    ExcludedPrefixNotSupported,
    #[error("too many excluded prefixes")]
    TooManyExcludedPrefixes,
}
