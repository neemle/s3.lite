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

/// What a call got back: status and the whole body.
pub(crate) struct Reply {
    pub status: u16,
    pub body: bytes::Bytes,
}

impl Reply {
pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| panic!("not JSON ({error}): {}", self.text()))
    }
}
