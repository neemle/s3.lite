use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;
use crate::jwt::parser::jwtgo::jwtgo;

// MapClaims - implements custom unmarshaller
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MapClaims {
    #[serde(rename = "accessKey", default, skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(flatten)]
    pub map_claims: jwtgo::MapClaims,
}

impl MapClaims {
// Set Adds new arbitrary claim keys and values.
    pub fn set(&mut self, key: &str, val: serde_json::Value) {
        self.map_claims.insert(key.to_string(), val);
    }

// Delete deletes a key named key.
    pub fn delete(&mut self, key: &str) {
        self.map_claims.remove(key);
    }

// Lookup returns the value and if the key is found.
    pub fn lookup(&self, key: &str) -> (String, bool) {
        let mut value = String::new();
        let mut ok = false;
        if let Some(vinterface) = self.map_claims.get(key) {
            ok = true;
            match vinterface.as_str() {
                Some(text) => value = text.to_string(),
                None => ok = false,
            }
        }
        (value, ok)
    }

// SetExpiry sets expiry in unix epoch secs
    pub fn set_expiry(&mut self, expiry: SystemTime) {
        let secs = expiry
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or_else(|before_epoch| -(before_epoch.duration().as_secs() as i64));
        self.map_claims.insert("exp".to_string(), serde_json::Value::from(secs));
    }

// SetAccessKey sets access key as jwt subject and custom
    // "accessKey" field.
    pub fn set_access_key(&mut self, access_key: &str) {
        self.map_claims
            .insert("sub".to_string(), serde_json::Value::from(access_key));
        self.map_claims
            .insert("accessKey".to_string(), serde_json::Value::from(access_key));
    }

// Valid - implements https://godoc.org/github.com/golang-jwt/jwt#Claims compatible
    // claims interface, additionally validates "accessKey" fields.
    pub fn valid(&self) -> Result<()> {
        jwtgo::map_claims_valid(&self.map_claims)?;

        if self.access_key == "" {
            return Err(anyhow::Error::new(jwtgo::new_validation_error(
                "accessKey/sub missing",
                jwtgo::VALIDATION_ERROR_CLAIMS_INVALID,
            )));
        }

        Ok(())
    }

// Map returns underlying low-level map claims.
    pub fn map(&self) -> jwtgo::MapClaims {
        self.map_claims.clone()
    }

// MarshalJSON marshals the MapClaims struct
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.map_claims).unwrap_or_default())
    }
}
