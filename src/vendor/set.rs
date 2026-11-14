//! vendor shim `set` (owner: G1) -- github.com/minio/minio-go/v7/pkg/set.
//! Same API as silo-pkg `set` (StringSet, NewStringSet, CreateStringSet, CopyStringSet), implemented in crate::pkg::set (G5).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use crate::pkg::set::*;
