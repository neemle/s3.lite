//! Integration tests of s3lite-crypto through its public contract (no access to crate internals).
mod knobs;
mod legacy_payload;
mod common;
mod json_body;
pub mod kes;
mod kes_client;
mod kes_mtls;
mod kes_rotation;
mod kms_builtin;
mod kms_config;
mod kms_types;
mod metadata;
mod panics;
mod sealing;
mod sse_http;
mod sse_roundtrip;
