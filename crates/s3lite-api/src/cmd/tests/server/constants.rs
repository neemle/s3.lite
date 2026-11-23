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

pub const ROOT_ACCESS_KEY: &str = "rootaccesskey";

pub const ROOT_SECRET_KEY: &str = "rootsecretkey1234";

pub(crate) const REGION: &str = "us-east-1";

pub(super) const DRIVES: usize = 4;
