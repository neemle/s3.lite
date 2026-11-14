//! PORT OF go-src/internal/config/subnet/subnet.go (44 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// LoggerWebhookName - subnet logger webhook target
pub const LoggerWebhookName: &str = "subnet";

pub fn errSiloSubnetDisabled() -> Error {
    anyhow!("MinIO SUBNET integration is disabled in Silo")
}

impl Config {
    // Upload given file content (payload) to specified URL
    pub fn Upload(&self, reqURL: &str, filename: &str, payload: &[u8]) -> Result<String> {
        Err(errSiloSubnetDisabled())
    }

    pub fn submitPost(&self, _: &reqwest::Request) -> Result<String> {
        Err(errSiloSubnetDisabled())
    }

    // Post submit 'payload' to specified URL
    pub fn Post(&self, reqURL: &str, payload: &serde_json::Value) -> Result<String> {
        Err(errSiloSubnetDisabled())
    }
}
