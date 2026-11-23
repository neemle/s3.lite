use crate::common::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, SingleHandler, TestGrid, setup_test_grid};
use s3lite_http::internal::rest;
use s3lite_rpc_client::env::internode_transport;
use s3lite_rpc_client::gob;
use s3lite_types::cmd::{BucketStats, BucketStatsMap};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

// The gob bodies the fake peer answers its REST calls with.
pub(super) struct GobAnswers {
    pub(super) speed: Vec<u8>,
    pub(super) failed_speed: Vec<u8>,
    pub(super) netperf: Vec<u8>,
    pub(super) mrf: Vec<u8>,
    pub(super) profiles: Vec<u8>,
}
