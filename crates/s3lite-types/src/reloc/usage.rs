//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use s3lite_gostd::vendor::errors;
use std::sync::LazyLock;

// AdminError - is a generic error for all admin APIs.
#[derive(Debug, Clone, Default)]
pub struct AdminError {
    pub Code: String,
    pub Message: String,
    pub StatusCode: i32,
}

impl AdminError {
    pub fn Error(&self) -> String {
        self.Message.clone()
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for AdminError {}

// OwnedErr - type-preserving copy of an error value we only hold by reference (Go passes `error` values around freely;
// anyhow::Error is not Clone). Replaces the lossy `anyhow!("{}", err)` / `anyhow!(err.to_string())` idiom: typed errors
// registered with errors::RegisterCloneable (see registerErrorCloners) keep their concrete type, io errors their kind.
pub fn OwnedErr<T: errors::ErrCopy + ?Sized>(e: &T) -> Error {
    errors::OwnedErr(e)
}

pub static errTierMissingCredentials: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierMissingCredentials".to_string(),
    Message: "Specified remote credentials are empty".to_string(),
    StatusCode: 403, // http.StatusForbidden
});

pub static errTierBackendInUse: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBackendInUse".to_string(),
    Message: "Specified remote tier is already in use".to_string(),
    StatusCode: 409, // http.StatusConflict
});

pub static errTierTypeUnsupported: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierTypeUnsupported".to_string(),
    Message: "Specified tier type is unsupported".to_string(),
    StatusCode: 400, // http.StatusBadRequest
});

pub static errTierBackendNotEmpty: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBackendNotEmpty".to_string(),
    Message: "Specified remote backend is not empty".to_string(),
    StatusCode: 400,
});

pub static errTierInvalidConfig: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierInvalidConfig".to_string(),
    Message: "Unable to setup remote tier, check tier configuration".to_string(),
    StatusCode: 400,
});
