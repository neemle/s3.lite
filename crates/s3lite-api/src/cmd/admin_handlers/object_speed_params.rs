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

/// What a client asks of the object speed test.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectSpeedParams {
    pub size: i64,
    pub concurrent: i64,
    pub duration: Duration,
    pub storage_class: String,
    pub bucket: String,
    pub autotune: bool,
    pub no_clear: bool,
    pub enable_sha256: bool,
    pub enable_multipart: bool,
}

impl ObjectSpeedParams {
/// The parameters of a request, with the defaults for what is missing or not a number.
    pub fn parse(form: impl Fn(&str) -> String) -> ObjectSpeedParams {
        ObjectSpeedParams {
            size: form(PEER_REST_SIZE).parse::<i64>().unwrap_or(64 * units::MIB),
            concurrent: form(PEER_REST_CONCURRENT).parse::<i64>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&form(PEER_REST_DURATION)).map(s3lite_time::SignedDuration::to_std).unwrap_or(Duration::from_secs(10)),
            storage_class: form(PEER_REST_STORAGE_CLASS).trim().to_string(),
            bucket: form(PEER_REST_BUCKET).trim().to_string(),
            autotune: form("autotune") == "true",
            no_clear: form("noclear") == "true",
            enable_sha256: form("enableSha256") == "true",
            enable_multipart: form("enableMultipart") == "true",
        }
    }
}
