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
use crate::auth::credentials::constants::{ACCESS_KEY_MAX_LEN, ACCESS_KEY_MIN_LEN, ACCOUNT_ON, SECRET_KEY_MAX_LEN, SECRET_KEY_MIN_LEN};
use crate::auth::credentials::credentials_key::{is_access_key_valid, is_secret_key_valid, time_sentinel};
use crate::auth::credentials::credentials::Credentials;

// sortedClaims - the claims with the keys of every object in sorted order (Go marshals maps that way, MapClaims included)
pub(super) fn sorted_claims(claims: &serde_json::Map<String, serde_json::Value>) -> serde_json::Map<String, serde_json::Value> {
    fn sort_value(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(object) => serde_json::Value::Object(sorted_claims(object)),
            serde_json::Value::Array(array) => serde_json::Value::Array(array.iter().map(sort_value).collect()),
            other => other.clone(),
        }
    }
    let mut keys: Vec<&String> = claims.keys().collect();
    keys.sort();
    keys.into_iter().map(|k| (k.clone(), sort_value(&claims[k]))).collect()
}

/// ExtractClaims extracts JWT claims from a security token using a secret key
pub fn extract_claims(token: &str, secret_key: &str) -> Result<jwt::MapClaims> {
    if token == "" || secret_key == "" {
        return Err(anyhow!("invalid argument"));
    }

    let mut claims = *jwt::new_map_claims();
    let secret_key = secret_key.to_string();
    let sts_token_callback = move |_claims: &jwt::MapClaims| -> Result<Vec<u8>> { Ok(secret_key.clone().into_bytes()) };

    jwt::parse_with_claims(token, &mut claims, Some(&sts_token_callback))?;

    Ok(claims)
}

/// CreateCredentials returns new credential with the given access key and secret key.
/// Error is returned if given access key or secret key are invalid length.
pub fn create_credentials(access_key: &str, secret_key: &str) -> Result<Credentials> {
    let mut cred = Credentials::default();
    if !is_access_key_valid(access_key) {
        return Err(anyhow!(
            "access key length should be between {} and {}",
            ACCESS_KEY_MIN_LEN,
            ACCESS_KEY_MAX_LEN
        ));
    }
    if !is_secret_key_valid(secret_key) {
        return Err(anyhow!(
            "secret key length should be between {} and {}",
            SECRET_KEY_MIN_LEN,
            SECRET_KEY_MAX_LEN
        ));
    }
    cred.access_key = access_key.to_string();
    cred.secret_key = secret_key.to_string();
    cred.expiration = time_sentinel();
    cred.status = ACCOUNT_ON.to_string();
    Ok(cred)
}
