use s3lite_time::Timestamp;
use s3lite_auth::auth;
use serde::{Deserialize, Serialize};

// UserIdentity represents a user's secret key and their status
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct UserIdentity {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::rfc3339_field")]
    pub revoked_before: Timestamp,
    #[serde(rename = "expiresAt", default, with = "s3lite_time::rfc3339_field")]
    pub expires_at: Timestamp,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "credentials", default)]
    pub credentials: auth::Credentials,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::rfc3339_field")]
    pub updated_at: Timestamp,
}
