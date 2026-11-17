//! PORT OF go-src/cmd/peer-s3-server.go (309 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use parking_lot::RwLock as PLRwLock;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use crate::vendor::errors;

// peerS3Bucket* query keys live in s3lite-rpc-proto (inter-node wire vocabulary shared with the clients).
pub use s3lite_rpc_proto::cmd::peer_s3_common::*;






