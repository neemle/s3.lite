//! S3 client v7 shim (owner: G6)
//!
//! `crate::s3_client::{New, NewCore, Client, Core, Options, ...}` == `s3client`;
//! `crate::s3_client::pkg::{set,tags,credentials,encrypt,s3utils,policy,replication}` == `.../v7/pkg/*`.
//! Both `crate::s3_client::pkg::credentials` and `crate::s3_client::credentials` resolve.
//!
//! The client is a real S3 client: Signature V4/V2 (`signer`), request building / retry / error
//! decoding (`request`), XML (`xml`), objects (`object`) and the s3.lite extensions (`snowball`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod pkg;
mod base;
mod types;
mod client;
mod object;
mod request;
pub mod signer;
mod snowball;
pub mod xml;

pub use pkg::{credentials, encrypt, policy, replication, s3utils, set, tags};

pub use types::*;
pub use client::*;
pub use object::Object;
pub use snowball::{SetSnowballContentResolver, SnowballContentResolver};
