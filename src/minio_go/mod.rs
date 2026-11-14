//! minio-go v7 shim (owner: G6)
//!
//! `crate::minio_go::{New, NewCore, Client, Core, Options, ...}` == `github.com/minio/minio-go/v7`;
//! `crate::minio_go::pkg::{set,tags,credentials,encrypt,s3utils,policy,replication}` == `.../v7/pkg/*`.
//! Both `crate::minio_go::pkg::credentials` and `crate::minio_go::credentials` resolve.
//!
//! The client is a real S3 client: Signature V4/V2 (`signer`), request building / retry / error
//! decoding (`request`), XML (`xml`), objects (`object`) and the MinIO extensions (`snowball`).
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
