//! vendor shim `tls` (owner: G2) -- alias of `crypto_tls` (Go crypto/tls); also re-exports `x509` (callers do `use tls::x509`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
pub use super::crypto_tls::*;
pub use super::x509;
