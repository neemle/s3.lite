#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! Vendor namespace of the services: the Go-stdlib/SDK mimic modules live in `s3lite-gostd`; the console family stays in
//! the root crate (it is an inbound adapter).
pub use s3lite_gostd::vendor::*;
pub use s3lite_s3select::vendor::{parquetgo, participle, simdjson};
pub mod crypto_tls {
    pub use s3lite_gostd::vendor::crypto_tls::*;
    pub use crate::pkg::certs::{GetRootCAs, Manager, NewManager};
}
