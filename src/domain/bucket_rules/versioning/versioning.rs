//! PORT OF go-src/internal/bucket/versioning/versioning.go (167 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;
use crate::pkg::wildcard;

/// State - enabled/disabled/suspended states
/// for multifactor and status of versioning.
pub type State = String;

// Various supported states
pub const Enabled: &str = "Enabled";
// Disabled  State = "Disabled" only used by MFA Delete not supported yet.
pub const Suspended: &str = "Suspended";

pub static errExcludedPrefixNotSupported: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("excluded prefixes extension supported only when versioning is enabled");
pub static errTooManyExcludedPrefixes: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("too many excluded prefixes");

/// ExcludedPrefix - holds individual prefixes excluded from being versioned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExcludedPrefix {
    #[serde(rename = "Prefix", default)]
    pub Prefix: String,
}

/// Versioning - Configuration for bucket versioning.
// XMLName `xml:"VersioningConfiguration"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "VersioningConfiguration")]
pub struct Versioning {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub XMLNS: String,
    // MFADelete State    `xml:"MFADelete,omitempty"` // not supported yet.
    #[serde(rename = "Status", default, skip_serializing_if = "String::is_empty")]
    pub Status: State,
    // MinIO extension - allows selective, prefix-level versioning exclusion.
    // Requires versioning to be enabled
    #[serde(rename = "ExcludedPrefixes", default, skip_serializing_if = "Vec::is_empty")]
    pub ExcludedPrefixes: Vec<ExcludedPrefix>,
    #[serde(rename = "ExcludeFolders", default, skip_serializing_if = "std::ops::Not::not")]
    pub ExcludeFolders: bool,
}

impl Versioning {
    /// Validate - validates the versioning configuration
    pub fn Validate(&self) -> Result<()> {
        let v = self;
        // Not supported yet
        // switch v.MFADelete {
        // case Enabled, Disabled:
        // default:
        // 	return Errorf("unsupported MFADelete state %s", v.MFADelete)
        // }
        match v.Status.as_str() {
            Enabled => {
                const maxExcludedPrefixes: usize = 10;
                if v.ExcludedPrefixes.len() > maxExcludedPrefixes {
                    return Err(errClone(&errTooManyExcludedPrefixes));
                }
            }
            Suspended => {
                if v.ExcludedPrefixes.len() > 0 {
                    return Err(errClone(&errExcludedPrefixNotSupported));
                }
            }
            _ => {
                return Err(Errorf(format!("unsupported Versioning status {}", v.Status)));
            }
        }
        Ok(())
    }

    /// Enabled - returns true if versioning is enabled
    pub fn Enabled(&self) -> bool {
        self.Status == Enabled
    }

    /// Versioned returns if 'prefix' has versioning enabled or suspended.
    pub fn Versioned(&self, prefix: &str) -> bool {
        self.PrefixEnabled(prefix) || self.PrefixSuspended(prefix)
    }

    /// PrefixEnabled - returns true if versioning is enabled at the bucket and given
    /// prefix, false otherwise.
    pub fn PrefixEnabled(&self, prefix: &str) -> bool {
        let v = self;
        if v.Status != Enabled {
            return false;
        }

        if prefix == "" {
            return true;
        }
        if v.ExcludeFolders && prefix.ends_with("/") {
            return false;
        }

        for sprefix in v.ExcludedPrefixes.iter() {
            // Note: all excluded prefix patterns end with `/` (See Validate)
            let mut sp = sprefix.Prefix.clone();
            sp.push_str("*");

            let matched = wildcard::MatchSimple(&sp, prefix);
            if matched {
                return false;
            }
        }
        true
    }

    /// Suspended - returns true if versioning is suspended
    pub fn Suspended(&self) -> bool {
        self.Status == Suspended
    }

    /// PrefixSuspended - returns true if versioning is suspended at the bucket level
    /// or suspended on the given prefix.
    pub fn PrefixSuspended(&self, prefix: &str) -> bool {
        let v = self;
        if v.Status == Suspended {
            return true;
        }
        if v.Status == Enabled {
            if prefix == "" {
                return false;
            }
            if v.ExcludeFolders && prefix.ends_with("/") {
                return true;
            }

            for sprefix in v.ExcludedPrefixes.iter() {
                // Note: all excluded prefix patterns end with `/` (See Validate)
                let mut sp = sprefix.Prefix.clone();
                sp.push_str("*");
                let matched = wildcard::MatchSimple(&sp, prefix);
                if matched {
                    return true;
                }
            }
        }
        false
    }

    /// PrefixesExcluded returns true if v contains one or more excluded object
    /// prefixes or if ExcludeFolders is true.
    pub fn PrefixesExcluded(&self) -> bool {
        self.ExcludedPrefixes.len() > 0 || self.ExcludeFolders
    }
}

/// ParseConfig - parses data in given reader to VersioningConfiguration.
pub fn ParseConfig(reader: &mut dyn std::io::Read) -> Result<Versioning> {
    let mut buf = String::new();
    reader.read_to_string(&mut buf)?;
    let v: Versioning = quick_xml::de::from_str(&buf)?;
    v.Validate()?;
    Ok(v)
}
