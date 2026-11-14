//! s3.lite-auth (Z0): credentials, JWT, SigV2/SigV4 verification primitives. Old paths
//! (`internal::{auth,jwt,jwt_v4}`, `cmd::jwt`) stay alive through re-export seams.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod auth;
pub mod jwt;
pub mod jwt_v4;
