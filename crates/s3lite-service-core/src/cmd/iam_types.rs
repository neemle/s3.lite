//! The vocabulary of the IAM store layer that the rest of the core names (the IAM revision protocol values of site
//! replication, the JWT claims helper, the decryption of stored configuration) without depending on the identity store,
//! which is the crate `s3lite-iam`.
#![warn(unused_must_use)]
#![allow(unused_imports, reason = "a pull-back target: it keeps the broad name environment of the stems its items were cut from")]
use anyhow::{Result, anyhow};
use crate::cmd::hub_ports::SiteReplicationState;
use crate::cmd::lowered::{AuthCtx, get_token_signing_key};
use crate::cmd::request_auth_types::get_claims_from_token_with_secret_with;
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::env::EngineHost;
use s3lite_host_ports::access::KmsAccess;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::iam::UserIdentity;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::logger;
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::pkg::policy;
use chrono::{DateTime, Utc};
use crate::internal::config;
use crate::internal::jwt;
use crate::pkg::env;
use crate::domain::kernel::pathx;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn extract_jwt_claims(auth: &AuthCtx, identity: &UserIdentity) -> Result<jwt::MapClaims> {
    let mut keys: Vec<String> = Vec::with_capacity(3);

    // Append credentials secret key itself
    keys.push(identity.credentials.secret_key.clone());

    // Use site-replication credentials if found
    if auth.repl.site_replication_sys.is_enabled() {
        let secret_key = match get_token_signing_key(auth) {
            Err(error) => return Err(anyhow!("{}: {}", TokenKeyError::SigningKeyUnavailable.to_string(), error)),
            Ok(secret_key) => secret_key,
        };
        keys.push(secret_key);
    }

    // Iterate over all keys and return with the first successful claim extraction
    let mut jwt_claims: Result<jwt::MapClaims> = Err(anyhow!("no signing key"));
    for key in &keys {
        jwt_claims = get_claims_from_token_with_secret_with(auth, &identity.credentials.session_token, key);
        if jwt_claims.is_ok() {
            break;
        }
    }
    jwt_claims
}

// Token signing key failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TokenKeyError {
    #[error("token signing key unavailable")]
    SigningKeyUnavailable,
}

// decryptData
pub async fn decrypt_data_with(auth: &AuthCtx<'_>, ctx: &Ctx, data: &[u8], obj_path: &str) -> Result<Vec<u8>> {
    if let Some(error) = ctx.err() {
        return Err(error.into());
    }
    if std::str::from_utf8(data).is_ok() {
        return Ok(data.to_vec());
    }

    let legacy_error = match s3lite_crypto::internal::crypto::legacy_payload::decrypt_data(&auth.iam.active_cred.read().string(), std::io::Cursor::new(data.to_vec())) {
        Ok(plain) => return Ok(plain),
        Err(error) => error,
    };
    let Some(gkms) = auth.host.kms.kms() else {
        return Err(legacy_error);
    };
    let sys = auth.host.node.sys_dirs();
    let context = kms::Context::from([(sys.meta().to_string(), pathx::join(&[sys.meta(), obj_path]))]);
    if let Ok(plain) = config::decrypt_bytes(&gkms, data, &context).await {
        return Ok(plain);
    }
    // Cancellation must not trigger the legacy associated-data fallback.
    if let Some(error) = ctx.err() {
        return Err(error.into());
    }
    config::decrypt_bytes(&gkms, data, &kms::Context::from([(sys.meta().to_string(), obj_path.to_string())])).await
}

// The server owns this additive protocol, without changing the client SDK or
// overloading a policy/document field. Old servers reject the dedicated route
// before applying any change that would lose revocation or member metadata.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "iamReplicationItem")]
pub struct IamReplicationItem {
    #[serde(flatten)]
    pub sriam_item: admin_types::SRIAMItem, // embedded
    #[serde(rename = "stsExpiresAt", default)]
    pub sts_expires_at: Timestamp,
    #[serde(rename = "groupGrants", default, skip_serializing_if = "HashMap::is_empty")]
    pub group_grants: HashMap<String, Timestamp>,
    #[serde(rename = "groupSnapshot", default, skip_serializing_if = "std::ops::Not::not")]
    pub group_snapshot: bool,
    #[serde(rename = "userRevocation", default, skip_serializing_if = "Option::is_none")]
    pub user_revocation: Option<IamUserBoundary>,
    #[serde(rename = "groupRevocation", default, skip_serializing_if = "Option::is_none")]
    pub group_revocation: Option<IamGroupBoundary>,
    #[serde(rename = "revokedBefore", default)]
    pub revoked_before: Timestamp,
}

// Go embedded-struct field promotion (item.Type, item.Name, ...)
impl std::ops::Deref for IamReplicationItem {
    type Target = admin_types::SRIAMItem;
    fn deref(&self) -> &Self::Target { &self.sriam_item }
}

impl std::ops::DerefMut for IamReplicationItem {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.sriam_item }
}

#[derive(Debug, Default)]
pub struct IamRevisionMetrics {
    pub heal_failures: AtomicU64,
    pub heal_last_success: AtomicI64,
    pub heal_duration_millis: AtomicI64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "iamRevisionBatch")]
pub struct IamRevisionBatch {
    #[serde(rename = "version")]
    pub version: i64,
    #[serde(rename = "items")]
    pub items: Vec<IamReplicationItem>,
}

pub const IAM_REVISION_PROTOCOL: i64 = 1;

pub const MAX_IAM_REVISION_BATCH: usize = 128;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "iamUserBoundary")]
pub struct IamUserBoundary {
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "before")]
    pub before: Timestamp,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "iamGroupBoundary")]
pub struct IamGroupBoundary {
    #[serde(rename = "group")]
    pub group: String,
    #[serde(rename = "before")]
    pub before: Timestamp,
}
