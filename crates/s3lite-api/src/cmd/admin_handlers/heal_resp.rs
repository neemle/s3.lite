use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;

#[derive(Debug, Clone, Default)]
pub struct HealResp {
    pub resp_bytes: Vec<u8>,
    pub api_err: APIError,
    pub err_body: String,
}

impl HealResp {
/// The error of the reply: the API error, with the message of the heal when it has one.
    pub fn error(&self) -> APIError {
        let mut err = self.api_err.clone();
        if !self.err_body.is_empty() {
            err.description = self.err_body.clone();
        }
        err
    }

/// The body of the reply once the answer is on its way: the heal status, or the JSON of the error.
    pub fn body(&self, ctx: &Ctx, path: &str, deployment_id: &str) -> Bytes {
        if self.api_err == *NO_ERROR {
            return Bytes::from(self.resp_bytes.clone());
        }
        Bytes::from(encode_response_json(&get_api_error_response(ctx, self.error(), path, "", deployment_id)))
    }
}
