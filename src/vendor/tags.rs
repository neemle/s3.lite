//! vendor shim `tags` (owner: G3) -- github.com/minio/minio-go/v7/pkg/tags; the real port lives in
//! `crate::minio_go::pkg::tags` (G6c), this is an alias.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use crate::minio_go::pkg::tags::*;
