#![warn(unused_must_use)]
//! madmin-go v3 tier-commands.go / tier-config.go / tier-*.go: remote (warm) tier configuration and stats.
use s3lite_time::Timestamp;
use crate::prelude::*;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// TierConfigVer refers to the current tier config version
pub const TIER_CONFIG_VER: &str = "v1";

// ---------------------------------------------------------------------------
// TierType
// ---------------------------------------------------------------------------

/// TierType enumerates different remote tier backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TierType(pub i32);

impl Default for TierType {
    fn default() -> Self {
        UNSUPPORTED
    }
}

/// Unsupported refers to remote tier backend that is not supported in this version
pub const UNSUPPORTED: TierType = TierType(0);
/// S3 refers to AWS S3 compatible backend
pub const S3: TierType = TierType(1);
/// Azure refers to Azure Blob Storage
pub const AZURE: TierType = TierType(2);
/// GCS refers to Google Cloud Storage
pub const GCS: TierType = TierType(3);
/// s3.lite refers to s3.lite object storage backend
pub const SRV: TierType = TierType(4);

impl TierType {
    /// String returns the name of tt's remote tier backend.
    pub fn string(&self) -> String {
        match *self {
            S3 => "s3".to_string(),
            AZURE => "azure".to_string(),
            GCS => "gcs".to_string(),
            SRV => "minio".to_string(),
            _ => "unsupported".to_string(),
        }
    }

    /// NewTierType creates a TierType from its name (Go: ParseTierType-ish switch in UnmarshalJSON).
    pub fn from_name(name: &str) -> TierType {
        match name {
            "s3" | "S3" => S3,
            "azure" | "Azure" => AZURE,
            "gcs" | "GCS" => GCS,
            "minio" | "MinIO" => SRV,
            _ => UNSUPPORTED,
        }
    }
}

impl std::fmt::Display for TierType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

impl Serialize for TierType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for TierType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(TierType::from_name(&text))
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
    pub tenant_id: String,
    #[serde(rename = "ClientID", skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    #[serde(rename = "ClientSecret", skip_serializing_if = "String::is_empty")]
    pub client_secret: String,
}

mod b64bytes {
    use base64::Engine as _;
    pub fn serialize<S: serde::Serializer>(value: &Vec<u8>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(value))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
        use serde::Deserialize;
        let text: Option<String> = Option::deserialize(deserializer)?;
        match text {
            None => Ok(Vec::new()),
            Some(text) => base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).map_err(serde::de::Error::custom),
        }
    }
}

/// TierCreds is used to pass remote tier credentials in a tier-edit operation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierCreds {
    #[serde(rename = "access", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "secret", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,

    #[serde(rename = "awsrole")]
    pub aws_role: bool,
    #[serde(rename = "awsroleWebIdentity", skip_serializing_if = "String::is_empty")]
    pub aws_role_web_identity_token_file: String,
    #[serde(rename = "awsroleARN", skip_serializing_if = "String::is_empty")]
    pub aws_role_arn: String,

    #[serde(rename = "azSP")]
    pub az_sp: ServicePrincipalAuth,

    #[serde(rename = "creds", with = "b64bytes")]
    pub creds_json: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Per-backend configs
// ---------------------------------------------------------------------------

/// TierAzure represents the remote tier configuration for Azure Blob Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierAzure {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccountName", skip_serializing_if = "String::is_empty")]
    pub account_name: String,
    #[serde(rename = "AccountKey", skip_serializing_if = "String::is_empty")]
    pub account_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "SPAuth")]
    pub sp_auth: ServicePrincipalAuth,
}

impl TierAzure {
    /// IsSPEnabled returns true if all service principal details are provided
    pub fn is_sp_enabled(&self) -> bool {
        self.sp_auth.tenant_id != "" || self.sp_auth.client_id != "" || self.sp_auth.client_secret != ""
    }
}

/// TierGCS represents the remote tier configuration for Google Cloud Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierGCS {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "Creds", skip_serializing_if = "String::is_empty")]
    pub creds: String, // base64 encoding of credentials.json FIXME: unexport (?)
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
}

impl TierGCS {
    /// GetCredentialJSON method returns the credentials JSON (base64 URL decoded `Creds`).
    pub fn get_credential_json(&self) -> Result<Vec<u8>> {
        Ok(base64::engine::general_purpose::URL_SAFE.decode(self.creds.as_bytes())?)
    }
}

/// TierSrv represents the remote tier configuration for s3.lite object storage backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierSrv {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
}

/// TierS3 represents the remote tier configuration for AWS S3 compatible backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierS3 {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,

    #[serde(rename = "AWSRole", skip_serializing_if = "std::ops::Not::not")]
    pub aws_role: bool,
    #[serde(rename = "AWSRoleWebIdentityTokenFile", skip_serializing_if = "String::is_empty")]
    pub aws_role_web_identity_token_file: String,
    #[serde(rename = "AWSRoleARN", skip_serializing_if = "String::is_empty")]
    pub aws_role_arn: String,
    #[serde(rename = "AWSRoleSessionName", skip_serializing_if = "String::is_empty")]
    pub aws_role_session_name: String,
    #[serde(rename = "AWSRoleDurationSeconds", skip_serializing_if = "is_zero_i64")]
    pub aws_role_duration_seconds: i64,
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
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
    #[serde(rename = "MinIO", skip_serializing_if = "Option::is_none")]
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

// ---------------------------------------------------------------------------
// Tier stats (data usage info)
// ---------------------------------------------------------------------------

/// TierStats returns per-tier stats of all configured tiers (incl. internal hot tier)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierStats {
    #[serde(rename = "totalSize")]
    pub total_size: u64,
    #[serde(rename = "numVersions")]
    pub num_versions: i64,
    #[serde(rename = "numObjects")]
    pub num_objects: i64,
}

/// DailyTierStats is used to return per tier stats for the last 24hrs, hourly granularity
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyTierStats {
    #[serde(rename = "Bins")]
    pub bins: [TierStats; 24],
    #[serde(rename = "UpdatedAt")]
    pub updated_at: Timestamp,
}

/// TierInfo contains tier name, type and statistics
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Type")]
    pub type_: String,
    #[serde(rename = "Stats")]
    pub stats: TierStats,
    #[serde(rename = "DailyStats")]
    pub daily_stats: DailyTierStats,
}

// Failures of a tier configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TierConfigError {
    /// Error returned by tier configuration validation.
    #[error("Tier name can't be empty")]
    NameEmpty,
    #[error("Invalid tier config")]
    InvalidConfig,
    #[error("Invalid tier config version")]
    InvalidConfigVersion,
    #[error("Unsupported tier type")]
    TypeUnsupported,
}
