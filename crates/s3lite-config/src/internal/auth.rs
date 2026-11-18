//! The two default credentials the configuration model needs (`config::DefaultKVS` for the `credentials`-less root
//! user). Private copy of `s3lite-auth`'s constants; `tests/config_auth_defaults.rs` in the root crate pins them.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) const DEFAULT_ACCESS_KEY: &str = "minioadmin";
pub(crate) const DEFAULT_SECRET_KEY: &str = "minioadmin";
