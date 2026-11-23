use crate::cmd::*;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;
use axum::body::Body;
use crate::internal::{auth, hash};
use crate::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tower::ServiceExt;

/// How a test server starts.
pub(crate) struct Setup {
    /// The pools of four drives each.
    pub pools: usize,
    /// Lines of the server config (`sub-system key=value ...`), set before the identity providers initialize.
    pub config_lines: Vec<String>,
    /// Serve the surfaces and the S3 front on a real loopback port (the server then is its own S3 endpoint, as it is booted).
    pub listen: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { pools: 1, config_lines: Vec::new(), listen: false }
    }
}
