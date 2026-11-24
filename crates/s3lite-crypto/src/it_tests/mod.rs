//! Integration tests of s3lite-crypto through its public contract (no access to crate internals).
pub(crate) mod knobs;
pub(crate) mod legacy_payload;
pub(crate) mod common;
pub mod kes;
pub(crate) mod kes_client;
pub(crate) mod kes_mtls;
pub(crate) mod kms_builtin;
pub(crate) mod kms_config;
pub(crate) mod kms_types;
pub(crate) mod metadata;
pub(crate) mod panics;
pub(crate) mod sealing;
pub(crate) mod sse_http;
pub(crate) mod sse_roundtrip;
