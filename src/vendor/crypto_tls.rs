//! Root facade of the gostd `vendor::crypto_tls` shim: the certificate manager (pkg::certs) is not part of the gostd
//! crate, but Go-style callers reach it through their `tls` import.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub use s3lite_gostd::vendor::crypto_tls::*;
pub use crate::pkg::certs::{GetRootCAs, Manager, NewManager};
