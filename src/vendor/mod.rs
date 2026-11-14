#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! Root vendor namespace: the Go-stdlib/SDK mimic modules live in `s3lite-gostd` (re-exported here
//! so every `crate::vendor::x` path keeps resolving); the console family and the s3select engines stay.
pub use s3lite_gostd::vendor::*;
pub mod console;
pub mod console_api;
pub mod console_objects;
pub mod console_operations;
pub mod consoleapi;
pub mod consolecerts;
pub mod consoleoauth2;
pub mod crypto_tls;
pub mod jwtgo;
pub mod parquetgo;
pub mod participle;
pub mod set;
pub mod simdjson;
pub mod tags;
pub mod zip;
