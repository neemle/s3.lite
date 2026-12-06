use crate::cmd::*;
use crate::internal::http as xhttp;
use bytes::Bytes;
use crate::cmd::{
    ReqHead, multipart_checksum_type, parse_request_token,
    proxy_request,
};
use anyhow::{Result, anyhow};
use s3lite_time::Timestamp;
use s3lite_hash::internal::hash;
use std::collections::HashMap;
use std::sync::Arc;
use crate::cmd::shared_with_handlers::proxy_ctx::ProxyCtx;
use crate::cmd::shared_with_handlers::proxied::Proxied;

pub(super) fn zip_entry_options(mode: u32, mtime: Timestamp) -> zip::write::SimpleFileOptions {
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

pub fn set_http_server(infra: &InfraState, life: &LifeState, server: Option<Arc<xhttp::Server>>) {
    let _g = infra.obj_layer_mutex.write();
    *life.http_server.write() = server;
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
                metadata.get(hash::SRV_MULTIPART_CHECKSUM.get()).cloned().unwrap_or_default(), got.string()).into()),
            ..Default::default()
        }));
    }
    if !got.is_set() {
        reader.add_server_side_checksum_hasher(want);
    }
    Ok(())
}

pub async fn proxy_request_by_token(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), token: &str, return_err: bool) -> (String, Proxied) {
    let (sub_token, node_index) = parse_request_token(token);
    if node_index < 0 {
        return (sub_token, Proxied::default());
    }
    (sub_token, proxy_request_by_node_index(pc, call, node_index, return_err).await)
}

pub async fn proxy_request_by_node_index(pc: &ProxyCtx<'_>, call: (&ReqHead, &Bytes), index: i32, return_err: bool) -> Proxied {
    let endpoint = usize::try_from(index).ok().and_then(|i| pc.rt.node.proxy_endpoints().get(i).cloned());
    let Some(ep) = endpoint.filter(|ep| !ep.is_local) else {
        return Proxied::default();
    };
    let (success, reply) = proxy_request(pc, call.0, call.1, ep, return_err).await;
    Proxied { proxied: true, success, reply }
}
