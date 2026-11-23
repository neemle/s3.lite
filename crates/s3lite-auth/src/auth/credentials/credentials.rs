use crate::auth::credentials::credentials_key::default_expiration;
use rand::TryRng as _;
use subtle::ConstantTimeEq;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use chrono::{TimeZone, Utc};
use std::io::Read;
use crate::jwt;
use crate::auth::credentials::constants::{ACCOUNT_OFF, IAM_POLICY_CLAIM_NAME_SA};
use crate::auth::credentials::credentials_key::{is_access_key_valid, is_secret_key_valid, is_zero, time_sentinel, zero_time};

/// Credentials holds access and secret keys.
// TODO(port): xml tags (AccessKeyId, SecretAccessKey, SessionToken, Expiration; rest "-") need quick-xml handling
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(rename = "accessKey", default, skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "secretKey", default, skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "sessionToken", default)]
    pub session_token: String,
    #[serde(rename = "expiration", default = "default_expiration")]
    pub expiration: Timestamp,
    #[serde(rename = "status", default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(rename = "parentUser", default, skip_serializing_if = "String::is_empty")]
    pub parent_user: String,
    #[serde(rename = "groups", default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    #[serde(rename = "claims", default, skip_serializing_if = "HashMap::is_empty")]
    pub claims: HashMap<String, serde_json::Value>,
    #[serde(rename = "name", default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "description", default, skip_serializing_if = "String::is_empty")]
    pub description: String,

    // Deprecated: In favor of Description - when reading credentials from
    // storage the value of this field is placed in the Description field above
    // if the existing Description from storage is empty.
    #[serde(rename = "comment", default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
}

impl Default for Credentials {
    fn default() -> Self {
        Credentials {
            access_key: String::new(),
            secret_key: String::new(),
            session_token: String::new(),
            expiration: zero_time(),
            status: String::new(),
            parent_user: String::new(),
            groups: Vec::new(),
            claims: HashMap::new(),
            name: String::new(),
            description: String::new(),
            comment: String::new(),
        }
    }
}

impl Credentials {
pub fn string(&self) -> String {
        let mut text = String::new();
        text.push_str(&self.access_key);
        text.push_str(":");
        text.push_str(&self.secret_key);
        if self.session_token != "" {
            text.push_str("\n");
            text.push_str(&self.session_token);
        }
        if !is_zero(&self.expiration) && self.expiration != time_sentinel() {
            text.push_str("\n");
            text.push_str(&self.expiration.to_string());
        }
        text
    }

/// IsExpired - returns whether Credential is expired or not.
    pub fn is_expired(&self) -> bool {
        if is_zero(&self.expiration) || self.expiration == time_sentinel() {
            return false;
        }

        self.expiration < Timestamp::now()
    }

/// IsTemp - returns whether credential is temporary or not.
    pub fn is_temp(&self) -> bool {
        self.session_token != "" && !is_zero(&self.expiration) && self.expiration != time_sentinel()
    }

/// IsServiceAccount - returns whether credential is a service account or not
    pub fn is_service_account(&self) -> bool {
        let ok = self.claims.contains_key(IAM_POLICY_CLAIM_NAME_SA);
        self.parent_user != "" && ok
    }

/// IsImpliedPolicy - returns if the policy is implied via ParentUser or not.
    pub fn is_implied_policy(&self) -> bool {
        if self.is_service_account() {
            return self.claims.get(IAM_POLICY_CLAIM_NAME_SA)
                == Some(&serde_json::Value::String("inherited-policy".to_string()));
        }
        false
    }

/// IsValid - returns whether credential is valid or not.
    pub fn is_valid(&self) -> bool {
        // Verify credentials if its enabled or not set.
        if self.status == ACCOUNT_OFF {
            return false;
        }
        is_access_key_valid(&self.access_key) && is_secret_key_valid(&self.secret_key) && !self.is_expired()
    }

/// Equal - returns whether two credentials are equal or not.
    pub fn equal(&self, ccred: &Credentials) -> bool {
        if !ccred.is_valid() {
            return false;
        }
        self.access_key == ccred.access_key
            && bool::from(self.secret_key.as_bytes().ct_eq(ccred.secret_key.as_bytes()))
            && bool::from(self.session_token.as_bytes().ct_eq(ccred.session_token.as_bytes()))
    }
}

impl std::fmt::Display for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
