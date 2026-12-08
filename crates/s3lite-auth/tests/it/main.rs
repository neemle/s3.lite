//! Integration tests of s3lite-auth: public contract only (`s3lite_auth::{auth, jwt, jwt_v4}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
mod common;
mod credentials;
mod reference_session_tokens;
mod jwt_hmac;
mod jwt_parts;
mod keys;
mod nested_json;
mod session_tokens;
mod v4_asymmetric;
mod v4_claims;
mod v4_methods;
mod v4_parser;
