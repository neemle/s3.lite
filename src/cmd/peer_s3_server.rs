//! PORT OF go-src/cmd/peer-s3-server.go (309 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use parking_lot::RwLock as PLRwLock;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
use crate::vendor::xsync;

// clone of an error value (anyhow::Error is not Clone)
fn cloneErr(e: &Option<Error>) -> Option<Error> {
    e.as_ref().map(|e| OwnedErr(&e))
}

// peerS3Bucket* query keys live in s3lite-rpc-proto (inter-node wire vocabulary shared with the clients).
pub use s3lite_rpc_proto::cmd::peer_s3_common::*;






