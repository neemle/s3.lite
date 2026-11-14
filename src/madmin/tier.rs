#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 tier-commands.go / tier-config.go / tier-*.go: remote (warm) tier configuration and stats.
use crate::prelude::*;
use base64::Engine as _;
use chrono::{DateTime, Utc};
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

// Error returned by tier configuration validation.
pub static ErrTierNameEmpty: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Tier name can't be empty");
pub static ErrTierInvalidConfig: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Invalid tier config");
pub static ErrTierInvalidConfigVersion: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Invalid tier config version");
pub static ErrTierTypeUnsupported: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Unsupported tier type");

/// TierConfigVer refers to the current tier config version
pub const TierConfigVer: &str = "v1";

// ---------------------------------------------------------------------------
// TierType
// ---------------------------------------------------------------------------

/// TierType enumerates different remote tier backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TierType(pub i32);

impl Default for TierType {
    fn default() -> Self {
        Unsupported
    }
}

/// Unsupported refers to remote tier backend that is not supported in this version
pub const Unsupported: TierType = TierType(0);
/// S3 refers to AWS S3 compatible backend
pub const S3: TierType = TierType(1);
/// Azure refers to Azure Blob Storage
pub const Azure: TierType = TierType(2);
/// GCS refers to Google Cloud Storage
pub const GCS: TierType = TierType(3);
/// s3.lite refers to s3.lite object storage backend
pub const MinIO: TierType = TierType(4);

impl TierType {
    /// String returns the name of tt's remote tier backend.
    pub fn String(&self) -> String {
        match *self {
            S3 => "s3".to_string(),
            Azure => "azure".to_string(),
            GCS => "gcs".to_string(),
            MinIO => "minio".to_string(),
            _ => "unsupported".to_string(),
        }
    }

    /// NewTierType creates a TierType from its name (Go: ParseTierType-ish switch in UnmarshalJSON).
    pub fn from_name(name: &str) -> TierType {
        match name {
            "s3" | "S3" => S3,
            "azure" | "Azure" => Azure,
            "gcs" | "GCS" => GCS,
            "minio" | "MinIO" => MinIO,
            _ => Unsupported,
        }
    }
}

impl std::fmt::Display for TierType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.String())
    }
}

impl Serialize for TierType {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.String())
    }
}

impl<'de> Deserialize<'de> for TierType {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(TierType::from_name(&s))
    }
}

// ---------------------------------------------------------------------------
// Credentials updates
// ---------------------------------------------------------------------------

/// ServicePrincipalAuth holds fields for a successful SP authentication with Azure Blob storage
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServicePrincipalAuth {
    #[serde(rename = "TenantID", skip_serializing_if = "String::is_empty")]
    pub TenantID: String,
    #[serde(rename = "ClientID", skip_serializing_if = "String::is_empty")]
    pub ClientID: String,
    #[serde(rename = "ClientSecret", skip_serializing_if = "String::is_empty")]
    pub ClientSecret: String,
}

mod b64bytes {
    use base64::Engine as _;
    pub fn serialize<S: serde::Serializer>(v: &Vec<u8>, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let s: Option<String> = Option::deserialize(d)?;
        match s {
            None => Ok(Vec::new()),
            Some(s) => base64::engine::general_purpose::STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom),
        }
    }
}

/// TierCreds is used to pass remote tier credentials in a tier-edit operation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierCreds {
    #[serde(rename = "access", skip_serializing_if = "String::is_empty")]
    pub AccessKey: String,
    #[serde(rename = "secret", skip_serializing_if = "String::is_empty")]
    pub SecretKey: String,

    #[serde(rename = "awsrole")]
    pub AWSRole: bool,
    #[serde(rename = "awsroleWebIdentity", skip_serializing_if = "String::is_empty")]
    pub AWSRoleWebIdentityTokenFile: String,
    #[serde(rename = "awsroleARN", skip_serializing_if = "String::is_empty")]
    pub AWSRoleARN: String,

    #[serde(rename = "azSP")]
    pub AzSP: ServicePrincipalAuth,

    #[serde(rename = "creds", with = "b64bytes")]
    pub CredsJSON: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Per-backend configs
// ---------------------------------------------------------------------------

/// TierAzure represents the remote tier configuration for Azure Blob Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierAzure {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub Name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub Endpoint: String,
    #[serde(rename = "AccountName", skip_serializing_if = "String::is_empty")]
    pub AccountName: String,
    #[serde(rename = "AccountKey", skip_serializing_if = "String::is_empty")]
    pub AccountKey: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub Bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,
    #[serde(rename = "SPAuth")]
    pub SPAuth: ServicePrincipalAuth,
}

impl TierAzure {
    /// IsSPEnabled returns true if all service principal details are provided
    pub fn IsSPEnabled(&self) -> bool {
        self.SPAuth.TenantID != "" || self.SPAuth.ClientID != "" || self.SPAuth.ClientSecret != ""
    }
}

/// TierGCS represents the remote tier configuration for Google Cloud Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierGCS {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub Name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub Endpoint: String,
    #[serde(rename = "Creds", skip_serializing_if = "String::is_empty")]
    pub Creds: String, // base64 encoding of credentials.json FIXME: unexport (?)
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub Bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,
}

impl TierGCS {
    /// GetCredentialJSON method returns the credentials JSON (base64 URL decoded `Creds`).
    pub fn GetCredentialJSON(&self) -> Result<Vec<u8>> {
        Ok(base64::engine::general_purpose::URL_SAFE.decode(self.Creds.as_bytes())?)
    }
}

/// TierMinIO represents the remote tier configuration for s3.lite object storage backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierMinIO {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub Name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub Endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub AccessKey: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub SecretKey: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub Bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
}

/// TierS3 represents the remote tier configuration for AWS S3 compatible backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierS3 {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub Name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub Endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub AccessKey: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub SecretKey: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub Bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,

    #[serde(rename = "AWSRole", skip_serializing_if = "std::ops::Not::not")]
    pub AWSRole: bool,
    #[serde(rename = "AWSRoleWebIdentityTokenFile", skip_serializing_if = "String::is_empty")]
    pub AWSRoleWebIdentityTokenFile: String,
    #[serde(rename = "AWSRoleARN", skip_serializing_if = "String::is_empty")]
    pub AWSRoleARN: String,
    #[serde(rename = "AWSRoleSessionName", skip_serializing_if = "String::is_empty")]
    pub AWSRoleSessionName: String,
    #[serde(rename = "AWSRoleDurationSeconds", skip_serializing_if = "is_zero_i64")]
    pub AWSRoleDurationSeconds: i64,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

// ---------------------------------------------------------------------------
// TierConfig
// ---------------------------------------------------------------------------

/// TierConfig represents the different remote tier backend configurations supported.
/// The specific backend is identified by the Type field. It has a Version field to
/// allow for future changes to the config structure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierConfig {
    #[serde(rename = "Version")]
    pub Version: String,
    #[serde(rename = "Type")]
    pub Type: TierType,
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub Name: String,

    #[serde(rename = "S3", skip_serializing_if = "Option::is_none")]
    pub S3: Option<TierS3>,
    #[serde(rename = "Azure", skip_serializing_if = "Option::is_none")]
    pub Azure: Option<TierAzure>,
    #[serde(rename = "GCS", skip_serializing_if = "Option::is_none")]
    pub GCS: Option<TierGCS>,
    #[serde(rename = "MinIO", skip_serializing_if = "Option::is_none")]
    pub MinIO: Option<TierMinIO>,
}

impl TierConfig {
    /// Clone returns a copy of the TierConfig with secrets and sensitive information redacted. Like Go, all four
    /// type specific sections are present in the copy (zero valued unless they are the one of cfg.Type).
    pub fn Clone(&self) -> TierConfig {
        let mut s3 = TierS3::default();
        let mut az = TierAzure::default();
        let mut gcs = TierGCS::default();
        let mut m = TierMinIO::default();
        match self.Type {
            S3 => {
                s3 = self.S3.clone().unwrap_or_default();
                s3.SecretKey = "REDACTED".to_string();
            }
            Azure => {
                az = self.Azure.clone().unwrap_or_default();
                az.AccountKey = "REDACTED".to_string();
            }
            GCS => {
                gcs = self.GCS.clone().unwrap_or_default();
                gcs.Creds = "REDACTED".to_string();
            }
            MinIO => {
                m = self.MinIO.clone().unwrap_or_default();
                m.SecretKey = "REDACTED".to_string();
            }
            _ => {}
        }
        TierConfig { Version: self.Version.clone(), Type: self.Type.clone(), Name: self.Name.clone(), S3: Some(s3), Azure: Some(az), GCS: Some(gcs), MinIO: Some(m) }
    }

    /// UnmarshalJSON validates the unmarshalled tier config (Go: custom UnmarshalJSON). Use after serde.
    pub fn Validate(&self) -> Result<()> {
        if self.Version != TierConfigVer {
            return Err(crate::internal::ioutil::OwnedError(&ErrTierInvalidConfigVersion));
        }
        if self.Name == "" {
            return Err(crate::internal::ioutil::OwnedError(&ErrTierNameEmpty));
        }
        match self.Type {
            S3 if self.S3.is_some() => Ok(()),
            Azure if self.Azure.is_some() => Ok(()),
            GCS if self.GCS.is_some() => Ok(()),
            MinIO if self.MinIO.is_some() => Ok(()),
            S3 | Azure | GCS | MinIO => Err(crate::internal::ioutil::OwnedError(&ErrTierInvalidConfig)),
            _ => Err(crate::internal::ioutil::OwnedError(&ErrTierTypeUnsupported)),
        }
    }

    /// Endpoint returns the remote tier backend endpoint.
    pub fn Endpoint(&self) -> String {
        match self.Type {
            S3 => self.S3.as_ref().map(|c| c.Endpoint.clone()).unwrap_or_default(),
            Azure => self.Azure.as_ref().map(|c| c.Endpoint.clone()).unwrap_or_default(),
            GCS => self.GCS.as_ref().map(|c| c.Endpoint.clone()).unwrap_or_default(),
            MinIO => self.MinIO.as_ref().map(|c| c.Endpoint.clone()).unwrap_or_default(),
            _ => {
                // TODO(port): Go logs "Unexpected tier type" here
                String::new()
            }
        }
    }

    /// Bucket returns the remote tier backend bucket.
    pub fn Bucket(&self) -> String {
        match self.Type {
            S3 => self.S3.as_ref().map(|c| c.Bucket.clone()).unwrap_or_default(),
            Azure => self.Azure.as_ref().map(|c| c.Bucket.clone()).unwrap_or_default(),
            GCS => self.GCS.as_ref().map(|c| c.Bucket.clone()).unwrap_or_default(),
            MinIO => self.MinIO.as_ref().map(|c| c.Bucket.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Prefix returns the remote tier backend prefix.
    pub fn Prefix(&self) -> String {
        match self.Type {
            S3 => self.S3.as_ref().map(|c| c.Prefix.clone()).unwrap_or_default(),
            Azure => self.Azure.as_ref().map(|c| c.Prefix.clone()).unwrap_or_default(),
            GCS => self.GCS.as_ref().map(|c| c.Prefix.clone()).unwrap_or_default(),
            MinIO => self.MinIO.as_ref().map(|c| c.Prefix.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Region returns the remote tier backend region.
    pub fn Region(&self) -> String {
        match self.Type {
            S3 => self.S3.as_ref().map(|c| c.Region.clone()).unwrap_or_default(),
            Azure => self.Azure.as_ref().map(|c| c.Region.clone()).unwrap_or_default(),
            GCS => self.GCS.as_ref().map(|c| c.Region.clone()).unwrap_or_default(),
            MinIO => self.MinIO.as_ref().map(|c| c.Region.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Tier stats (data usage info)
// ---------------------------------------------------------------------------

/// TierStats returns per-tier stats of all configured tiers (incl. internal hot tier)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierStats {
    #[serde(rename = "totalSize")]
    pub TotalSize: u64,
    #[serde(rename = "numVersions")]
    pub NumVersions: i64,
    #[serde(rename = "numObjects")]
    pub NumObjects: i64,
}

/// DailyTierStats is used to return per tier stats for the last 24hrs, hourly granularity
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyTierStats {
    #[serde(rename = "Bins")]
    pub Bins: [TierStats; 24],
    #[serde(rename = "UpdatedAt")]
    pub UpdatedAt: crate::domain::kernel::gotime::Time,
}

/// TierInfo contains tier name, type and statistics
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierInfo {
    #[serde(rename = "Name")]
    pub Name: String,
    #[serde(rename = "Type")]
    pub Type: String,
    #[serde(rename = "Stats")]
    pub Stats: TierStats,
    #[serde(rename = "DailyStats")]
    pub DailyStats: DailyTierStats,
}
