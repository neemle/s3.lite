use s3lite_kernel::vendor_key;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::constants::{AZURE, GCS, S3, SRV, TIER_CONFIG_VER};
use crate::tier::TierType;
use crate::tier::TierAzure;
use crate::tier::TierGCS;
use crate::tier::TierSrv;
use crate::tier::TierS3;
use crate::tier::TierConfigError;

#[cfg(test)]
#[path = "tier_config_regression_tests.rs"]
mod regression_tests;

// ---------------------------------------------------------------------------
// TierConfig
// ---------------------------------------------------------------------------

// The section of a remote tier of the same product, under the vendor name in its brand spelling.
vendor_key!(srv_section_key, Ident::brand(""));

/// TierConfig represents the different remote tier backend configurations supported.
/// The specific backend is identified by the Type field. It has a Version field to
/// allow for future changes to the config structure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierConfig {
    #[serde(rename = "Version")]
    pub version: String,
    #[serde(rename = "Type")]
    pub type_: TierType,
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,

    #[serde(rename = "S3", skip_serializing_if = "Option::is_none")]
    pub s3: Option<TierS3>,
    #[serde(rename = "Azure", skip_serializing_if = "Option::is_none")]
    pub azure: Option<TierAzure>,
    #[serde(rename = "GCS", skip_serializing_if = "Option::is_none")]
    pub gcs: Option<TierGCS>,
    #[serde(flatten, with = "srv_section_key", skip_serializing_if = "Option::is_none")]
    pub srv: Option<TierSrv>,
}

impl TierConfig {
/// Clone returns a copy of the TierConfig with secrets and sensitive information redacted. Like Go, all four
    /// type specific sections are present in the copy (zero valued unless they are the one of cfg.Type).
    pub fn duplicate(&self) -> TierConfig {
        let mut s3 = TierS3::default();
        let mut az = TierAzure::default();
        let mut gcs = TierGCS::default();
        let mut tier = TierSrv::default();
        match self.type_ {
            S3 => {
                s3 = self.s3.clone().unwrap_or_default();
                s3.secret_key = "REDACTED".to_string();
            }
            AZURE => {
                az = self.azure.clone().unwrap_or_default();
                az.account_key = "REDACTED".to_string();
                if !az.sp_auth.client_secret.is_empty() {
                    az.sp_auth.client_secret = "REDACTED".to_string();
                }
            }
            GCS => {
                gcs = self.gcs.clone().unwrap_or_default();
                gcs.creds = "REDACTED".to_string();
            }
            SRV => {
                tier = self.srv.clone().unwrap_or_default();
                tier.secret_key = "REDACTED".to_string();
            }
            _ => {}
        }
        TierConfig { version: self.version.clone(), type_: self.type_.clone(), name: self.name.clone(), s3: Some(s3), azure: Some(az), gcs: Some(gcs), srv: Some(tier) }
    }

/// UnmarshalJSON validates the unmarshalled tier config (Go: custom UnmarshalJSON). Use after serde.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.version != TIER_CONFIG_VER {
            return Err(anyhow::Error::new(TierConfigError::InvalidConfigVersion));
        }
        if self.name == "" {
            return Err(anyhow::Error::new(TierConfigError::NameEmpty));
        }
        match self.type_ {
            S3 if self.s3.is_some() => Ok(()),
            AZURE if self.azure.is_some() => Ok(()),
            GCS if self.gcs.is_some() => Ok(()),
            SRV if self.srv.is_some() => Ok(()),
            S3 | AZURE | GCS | SRV => Err(anyhow::Error::new(TierConfigError::InvalidConfig)),
            _ => Err(anyhow::Error::new(TierConfigError::TypeUnsupported)),
        }
    }

/// Endpoint returns the remote tier backend endpoint.
    pub fn endpoint(&self) -> String {
        match self.type_ {
            S3 => self.s3.as_ref().map(|config| config.endpoint.clone()).unwrap_or_default(),
            AZURE => self.azure.as_ref().map(|config| config.endpoint.clone()).unwrap_or_default(),
            GCS => self.gcs.as_ref().map(|config| config.endpoint.clone()).unwrap_or_default(),
            SRV => self.srv.as_ref().map(|config| config.endpoint.clone()).unwrap_or_default(),
            _ => {
                // TODO(port): Go logs "Unexpected tier type" here
                String::new()
            }
        }
    }

/// Bucket returns the remote tier backend bucket.
    pub fn bucket(&self) -> String {
        match self.type_ {
            S3 => self.s3.as_ref().map(|config| config.bucket.clone()).unwrap_or_default(),
            AZURE => self.azure.as_ref().map(|config| config.bucket.clone()).unwrap_or_default(),
            GCS => self.gcs.as_ref().map(|config| config.bucket.clone()).unwrap_or_default(),
            SRV => self.srv.as_ref().map(|config| config.bucket.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

/// Prefix returns the remote tier backend prefix.
    pub fn prefix(&self) -> String {
        match self.type_ {
            S3 => self.s3.as_ref().map(|config| config.prefix.clone()).unwrap_or_default(),
            AZURE => self.azure.as_ref().map(|config| config.prefix.clone()).unwrap_or_default(),
            GCS => self.gcs.as_ref().map(|config| config.prefix.clone()).unwrap_or_default(),
            SRV => self.srv.as_ref().map(|config| config.prefix.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

/// Region returns the remote tier backend region.
    pub fn region(&self) -> String {
        match self.type_ {
            S3 => self.s3.as_ref().map(|config| config.region.clone()).unwrap_or_default(),
            AZURE => self.azure.as_ref().map(|config| config.region.clone()).unwrap_or_default(),
            GCS => self.gcs.as_ref().map(|config| config.region.clone()).unwrap_or_default(),
            SRV => self.srv.as_ref().map(|config| config.region.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }
}
