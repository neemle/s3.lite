//! The two default credentials the configuration model needs (`config::DefaultKVS` for the `credentials`-less root
//! user). Private copy of `s3lite-auth`'s constants; `tests/config_madmin_parity.rs` in the root crate pins them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) const DefaultAccessKey: &str = "minioadmin";
pub(crate) const DefaultSecretKey: &str = "minioadmin";
