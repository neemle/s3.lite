//! Go package `internal/config`: only the `notify` and `lambda` sub-systems live in this crate. The core (key/value
//! model, parse, help, certs) is `s3lite-config`, glob re-exported so the moved files keep their old paths.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod lambda;
pub mod notify;
pub(crate) use s3lite_config::internal::config::*;
