//! Vocabulary of the restore capability context that the core and the crates below it share.
#![warn(unused_must_use)]
use super::*;
use std::collections::HashMap;
use crate::cmd::NATIVE_RESTORE_CAPABILITY;
use s3lite_rpc_client::cmd::PeerOfflineError;
use s3lite_rpc_client::cmd::RESTORE_CAPABILITY_RPC;
use crate::cmd::RestoreCapabilityPeer;
use crate::cmd::RestorePeerClient;
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;

pub const PEER_REST_RESTORE_CAPABILITY: &str = "restore";
