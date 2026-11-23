use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

/// What the rounds of a verification have found out about the peers.
pub(crate) struct VerificationFindings {
    pub online_servers: usize,
    pub offline_endpoints: Vec<Error>,
    pub incorrect_configs: Vec<Error>,
}
