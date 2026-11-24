//! Integration tests of s3lite-auth: public contract only (`crate::{auth, jwt, jwt_v4}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
pub(crate) mod common;
pub(crate) mod credentials;
pub(crate) mod go_session_tokens;
pub(crate) mod jwt_hmac;
pub(crate) mod jwt_parts;
pub(crate) mod keys;
pub(crate) mod session_tokens;
pub(crate) mod v4_asymmetric;
pub(crate) mod v4_claims;
pub(crate) mod v4_methods;
pub(crate) mod v4_parser;
