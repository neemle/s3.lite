//! Items that the Go package keeps in handler files (`api_router`, `common_main`, `server_main`, the per-bucket-config
//! handlers, ...) but that the services need: relocated here so the services never depend on the inbound crate.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use bytes::Bytes;
use s3lite_service_core::cmd::DailyAllTierStats;
use serde::Deserialize;
use s3lite_sysio::fsmode::FileMode;
use s3lite_service_core::cmd::LockRequesterInfo;
use s3lite_service_core::cmd::MetricV2;
use s3lite_service_core::cmd::RealtimeMetrics;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::SRMetricsSummary;
use serde::Serialize;
use anyhow::anyhow;
use s3lite_xl_storage::cmd::open;
use s3lite_service_core::cmd::parse_request_token;
use crate::proxy_request;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_time::Timestamp;
use chrono::DateTime;
use chrono::Utc;
use s3lite_admin_types;
use s3lite_s3client as s3client;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::internal::config;
use crate::internal::event;
use s3lite_grid::internal::grid;
use s3lite_hash::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::pkg::env;
use s3lite_kernel::pkg::sync::errgroup;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Arc;


























pub const STS_REQUEST_BODY_LIMIT: i64 = 10 * (1 << 20); // 10 MiB




















pub const HEALTH_CHECK_READINESS_PATH: &str = "/ready";















// ServerProperties holds some server information such as, version, region
// uptime, etc..
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerProperties {
    #[serde(rename = "uptime")]
    pub uptime: i64,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "commitID")]
    pub commit_id: String,
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "region")]
    pub region: String,
    #[serde(rename = "sqsARN")]
    pub sqsarn: Vec<String>,
}

pub fn embed_file_in_zip(zip_writer: &mut ZipOut, name: &str, data: &[u8], file_mode: FileMode) -> Result<()> {
    // Send profiling data to zip as file
    zip_writer.add(name, file_mode.0, utc_now(), &mut std::io::Cursor::new(data))
}

/// ZipOut streams the admin exports (inspect, bucket and IAM metadata, profiles) as a zip. Entries carry data
/// descriptors, so the sink never has to seek; `close` writes the central directory and may be called twice.
pub struct ZipOut {
    archive: Option<zip::ZipWriter<zip::write::StreamWriter<Box<dyn std::io::Write + Send>>>>,
}

fn zip_entry_options(mode: u32, mtime: Timestamp) -> zip::write::SimpleFileOptions {
    let part = |value: u32| u8::try_from(value).unwrap_or(0);
    let year = u16::try_from(chrono::Datelike::year(&*mtime)).unwrap_or(1980);
    let stamp = zip::DateTime::from_date_and_time(
        year,
        part(chrono::Datelike::month(&*mtime)),
        part(chrono::Datelike::day(&*mtime)),
        part(chrono::Timelike::hour(&*mtime)),
        part(chrono::Timelike::minute(&*mtime)),
        part(chrono::Timelike::second(&*mtime)),
    );
    zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(mode & 0o777)
        .last_modified_time(stamp.unwrap_or(zip::DateTime::DEFAULT))
        .large_file(true)
}

impl ZipOut {
    pub fn new(sink: Box<dyn std::io::Write + Send>) -> ZipOut {
        ZipOut { archive: Some(zip::ZipWriter::new_stream(sink)) }
    }

    /// add writes one entry (a name that ends in a slash is a directory).
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, content: &mut dyn std::io::Read) -> Result<()> {
        let options = zip_entry_options(mode, mtime);
        let archive = self.archive.as_mut().ok_or_else(|| anyhow!("zip: writer closed"))?;
        if name.ends_with('/') {
            archive.add_directory(name, options)?;
            return Ok(());
        }
        archive.start_file(name, options)?;
        std::io::copy(content, archive)?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(archive) = self.archive.take() {
            archive.finish()?;
        }
        Ok(())
    }
}

/// ZipIn is an uploaded zip held in memory (bucket metadata and IAM imports).
pub struct ZipIn {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
}

impl ZipIn {
    pub fn new(data: Vec<u8>) -> Result<ZipIn> {
        Ok(ZipIn { archive: zip::ZipArchive::new(std::io::Cursor::new(data))? })
    }

    pub fn names(&self) -> Vec<String> {
        self.archive.file_names().flatten().map(std::borrow::Cow::into_owned).collect()
    }

    /// open returns the named entry; a missing one is an `io::ErrorKind::NotFound` error.
    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>> {
        self.archive.by_name(name).map_err(|error| match error {
            zip::result::ZipError::FileNotFound => std::io::Error::new(std::io::ErrorKind::NotFound, format!("open {name}: file does not exist")).into(),
            error => anyhow::Error::from(error),
        })
    }

    pub fn size(&mut self, name: &str) -> i64 {
        self.open(name).map_or(0, |f| f.size() as i64)
    }
}



















pub fn set_http_server(app: &AppState, server: Option<Arc<xhttp::Server>>) {
    let _g = app.infra.obj_layer_mutex.write();
    *app.life.http_server.write() = server;
}

// multipartChecksumType returns the base checksum type recorded when a
// multipart upload was created. The boolean reports whether an algorithm was
// recorded at all.
pub fn multipart_checksum_type(metadata: &HashMap<String, String>) -> (hash::ChecksumType, bool) {
    let algorithm = metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default();
    if algorithm.is_empty() {
        return (hash::CHECKSUM_NONE, false);
    }
    let checksum_type = hash::new_checksum_type(&algorithm, &metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default());
    if !checksum_type.is_set() {
        return (checksum_type, true);
    }
    (checksum_type.base(), true)
}

// prepareMultipartChecksumReader validates a supplied part checksum algorithm,
// or installs a server-side hasher when the client omitted the optional
// checksum. It must run before compression or encryption can consume reader.
pub fn prepare_multipart_checksum_reader(reader: &hash::Reader, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<()> {
    let (want, ok) = multipart_checksum_type(metadata);
    if !ok {
        return Ok(());
    }

    let mut got = reader.content_crc_type();
    if !got.is_set() && reader.server_side_checksum_type().is_set() {
        got = reader.server_side_checksum_type();
    }
    if !want.is_set() || (got.is_set() && got.base() != want) {
        return Err(anyhow::Error::new(InvalidArgument {
            bucket: bucket.to_string(),
            object: object.to_string(),
            err: Some(anyhow!("checksum missing, want {:?}, got {:?}",
                metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default(), got.string()).into()),
            ..Default::default()
        }));
    }
    if !got.is_set() {
        reader.add_server_side_checksum_hasher(want);
    }
    Ok(())
}

// getClusterMetaInfo gets information of the current cluster and
// returns it.
// This is not a critical function, and it is allowed
// to fail with a ten seconds timeout, returning nil.

// Admin API errors
pub const ADMIN_UPDATE_UNEXPECTED_FAILURE: &str = "XMinioAdminUpdateUnexpectedFailure";

pub const ADMIN_UPDATE_URL_NOT_REACHABLE: &str = "XMinioAdminUpdateURLNotReachable";

pub const ADMIN_UPDATE_APPLY_FAILURE: &str = "XMinioAdminUpdateApplyFailure";

/// What a proxied request needs from the node it runs on: the proxy endpoints (`rt`) and the context of the request.
pub struct ProxyCtx<'a> {
    pub rt: &'a RuntimeState,
    pub ctx: &'a Ctx,
}

/// A reply of another node, as the proxy collected it.
pub struct ProxiedReply {
    pub status: i32,
    pub headers: ::http::HeaderMap,
    pub body: Vec<u8>,
}

/// What proxying a request to another node came to: whether it was sent there, whether that worked, and the reply of the
/// other node (with `returnErr` the error of a failed proxying is a reply as well).
#[derive(Default)]
pub struct Proxied {
    pub proxied: bool,
    pub success: bool,
    pub reply: Option<ProxiedReply>,
}

pub async fn proxy_request_by_token(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), token: &str, return_err: bool) -> (String, Proxied) {
    let (sub_token, node_index) = parse_request_token(token);
    if node_index < 0 {
        return (sub_token, Proxied::default());
    }
    (sub_token, proxy_request_by_node_index(pc, call, node_index, return_err).await)
}










pub async fn proxy_request_by_node_index(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), index: i32, return_err: bool) -> Proxied {
    let endpoint = usize::try_from(index).ok().and_then(|i| pc.rt.proxy_endpoints.read().get(i).cloned());
    let Some(ep) = endpoint.filter(|ep| !ep.is_local) else {
        return Proxied::default();
    };
    let (success, reply) = proxy_request(pc, call.0, call.1, ep, return_err).await;
    Proxied { proxied: true, success, reply }
}






















// Grid payload codecs of the service types (the transport crate owns `RoundTripper` but must not name these types).
s3lite_grid::impl_round_tripper_msgp!(
    LockRequesterInfo,
    MetricV2,
    SRMetricsSummary,
    DailyAllTierStats,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
s3lite_grid::impl_round_tripper_serde!(RealtimeMetrics);

pub use s3lite_types::reloc::misc::get_url_scheme;


#[cfg(test)]
pub mod tests;
