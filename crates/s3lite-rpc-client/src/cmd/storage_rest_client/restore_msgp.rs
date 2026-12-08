use crate::pkg::net as xnet;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, NsScannerResp,
};
use s3lite_types::cmd::{
    DeleteVersionsErrsResp, FileInfoVersions,
};
use crate::internal::{grid, rest};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::PeerError;
use crate::prelude::Result;
use s3lite_errkit::WireCode;
use std::time::Duration;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use tokio::sync::mpsc;
use crate::cmd::storage_rest_client::constants::INVALID_HANDLER;
use crate::cmd::storage_rest_client::StorageRespBody;
use crate::cmd::storage_rest_client::CancelFunc;
use crate::cmd::storage_rest_client::MsgpReader;
use crate::cmd::storage_rest_client::MsgpType;

// Helper standing in for errors.Is(err, target): walks the error chain and compares messages.
pub fn storage_errors_is(err: &anyhow::Error, target: &dyn std::fmt::Display) -> bool {
    let target_text = target.to_string();
    err.chain().any(|cause| cause.to_string() == target_text)
}

pub(crate) fn context_with_timeout(ctx: &Ctx, duration: Duration) -> (Ctx, CancelFunc) {
    let child = ctx.with_timeout(duration); let cancel = child.clone();
    (child, CancelFunc(cancel))
}

pub fn is_network_error(err: Option<&anyhow::Error>) -> bool {
    let Some(err) = err else { return false };

    if let Some(nerr) = s3lite_errkit::find::<_, rest::NetworkError>(&err) {
        let down = xnet::is_network_or_host_down(&nerr.err, false);
        if down {
            return true;
        }
        if storage_errors_is(&nerr.err, &rest::ERR_CLIENT_CLOSED) {
            return true;
        }
    }
    if storage_errors_is(err, &*grid::ERR_DISCONNECTED) {
        return true;
    }
    // More corner cases suitable for storage REST API
    let es = err.to_string();
    // A peer node can be in shut down phase and proactively
    // return 503 server closed error, consider it as an offline node
    // http.ErrServerClosed.Error() == "http: Server closed"
    if es.contains("http: Server closed") {
        return true;
    }
    // Corner case, the server closed the connection with a keep-alive timeout
    // some requests are not retried internally, such as POST request with written body
    if es.contains("server closed idle connection") {
        return true;
    }

    false
}

// Converts network error to storageErr. This function is
// written so that the storageAPI errors are consistent
// across network disks.
pub fn to_storage_err(err: anyhow::Error) -> anyhow::Error {
    if is_network_error(Some(&err)) {
        return StorageError::DiskNotFound.into();
    }
    let text = err.to_string();
    // a stale drive is an offline drive for the caller
    match StorageError::from_wire(&text) {
        Some(StorageError::DiskStale) => return StorageError::DiskNotFound.into(),
        Some(known) => return known.into(),
        None => {}
    }
    restore_foreign_sentinel(&text).or_else(|| restore_transport(&text)).unwrap_or(err)
}

// The sentinels of other layers that a storage peer answers with (still text identical on both sides).
fn restore_foreign_sentinel(text: &str) -> Option<anyhow::Error> {
    PeerError::from_wire(text).map(anyhow::Error::from).or_else(|| AuthTokenError::from_wire(text).map(anyhow::Error::from))
}

// io.EOF / io.ErrUnexpectedEOF and the grid transport errors of a drive that went away. The mapping covers every
// text the grid layer itself answers with (`MuxProtoError`, `GridCtxError`, `StreamError`, the "Invalid Handler" answer
// of a peer that has no handler for the call) and the end-of-stream texts of the Rust readers; the wire texts are
// untouched, only the typed form on the receiving side is new.
fn restore_transport(text: &str) -> Option<anyhow::Error> {
    if matches!(text, "EOF" | "unexpected EOF" | "unexpected end of file" | "failed to fill whole buffer") {
        return Some(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    // a peer that does not serve this handler (whole connection or a drive's sub-route) is an inconsistent drive
    if text == grid::MuxProtoError::UnknownHandler.to_string() || text.starts_with(INVALID_HANDLER) {
        return Some(StorageError::InconsistentDisk.into());
    }
    restore_grid_sentinel(text)
}

// The grid answers a peer does not turn into a drive state keep their typed form.
fn restore_grid_sentinel(text: &str) -> Option<anyhow::Error> {
    grid::MuxProtoError::from_wire(text)
        .map(anyhow::Error::from)
        .or_else(|| grid::GridCtxError::from_wire(text).map(anyhow::Error::from))
        .or_else(|| grid::StreamError::from_wire(text).map(anyhow::Error::from))
}

// waitForHTTPResponse will wait for responses where keepHTTPResponseAlive has been used: filler bytes (32), then
// 0 and the payload, or 1 and the text of the error. The returned reader is positioned at the payload.
pub(crate) fn wait_for_http_response(resp_body: StorageRespBody) -> Result<MsgpReader> {
    let bytes = resp_body.0.into_inner();
    let filler = bytes.iter().take_while(|byte| **byte == 32).count();
    match bytes.get(filler) {
        None => Err(anyhow::anyhow!("EOF")), // io.EOF
        Some(0) => {
            let mut reader = std::io::Cursor::new(bytes);
            reader.set_position(filler as u64 + 1);
            Ok(reader)
        }
        Some(1) => Err(anyhow::anyhow!("{}", String::from_utf8_lossy(&bytes[filler + 1..]))),
        Some(byte) => Err(anyhow::anyhow!("unexpected filler byte: {byte}")),
    }
}

// One answer of the NSScanner stream: the usage update goes upstream (unless the call is cancelled), the final cache
// is kept for the caller. The response cannot be reused since it is sent upstream.
pub(super) async fn forward_scanner_resp(
    response: NsScannerResp,
    ctx: &Ctx,
    updates: &Option<mpsc::Sender<DataUsageEntry>>,
    fin: &Mutex<Option<Box<DataUsageCache>>>,
) -> Result<()> {
    if let Some(upd) = response.update
        && let Some(update) = updates
    {
        tokio::select! {
            _ = ctx.cancelled() => {}
            _ = update.send(*upd) => {}
        }
    }
    if let Some(f) = response.final_ {
        *fin.lock() = Some(f);
    }
    Ok(())
}

/// msgpMarshal is `v.MarshalMsg(nil)`.
pub fn msgp_marshal<T: MsgpType>(value: &T) -> Result<Vec<u8>> {
    value.msgp_marshal(Vec::new())
}

/// msgpDecode is `v.DecodeMsg(dec)`: decodes one msgp object at the reader position and advances past it.
pub fn msgp_decode<T: MsgpType>(dec: &mut MsgpReader) -> Result<T> {
    let pos = (dec.position() as usize).min(dec.get_ref().len());
    let mut value = T::default();
    let rest_len = {
        let data = &dec.get_ref()[pos..];
        value.msgp_unmarshal(data)?.len()
    };
    let used = dec.get_ref().len() - pos - rest_len;
    dec.set_position((pos + used) as u64);
    Ok(value)
}

/// msgpDecodeBytes is `msgp.Decode(r.Body, &v)` over a buffered body: the first object is decoded, anything
/// after it is ignored (the reference reader stops after one object as well).
pub fn msgp_decode_bytes<T: MsgpType>(raw: &[u8]) -> Result<T> {
    let mut value = T::default();
    value.msgp_unmarshal(raw)?;
    Ok(value)
}

// The msgp object of a REST answer body (fi.DecodeMsg(dec)).
pub(super) fn decode_msgp_body<T: MsgpType>(body: StorageRespBody) -> Result<T> {
    msgp_decode(&mut body.into_reader())
}

// The msgp object behind the filler bytes of a bulk answer.
pub(super) fn decode_answer<T: MsgpType>(body: StorageRespBody) -> Result<T> {
    wait_for_http_response(body).and_then(|mut reader| msgp_decode(&mut reader))
}

// io.ReadFull(r, buf): how much was read and what stopped it (an early end of the body is an unexpected EOF).
pub(super) fn read_full(body: StorageRespBody, buffer: &mut [u8]) -> (usize, Option<anyhow::Error>) {
    let data = body.0.into_inner();
    let n = data.len().min(buffer.len());
    buffer[..n].copy_from_slice(&data[..n]);
    (n, (n < buffer.len()).then(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into())) // io.EOF / io.ErrUnexpectedEOF
}

// The per-version errors a DeleteVersions answer carries; when it cannot be read, the error of every one of the `n`
// versions (one failure for all of them, or the decode failure for each).
pub(super) fn read_delete_versions_errs(resp_body: StorageRespBody, n: usize) -> std::result::Result<DeleteVersionsErrsResp, Vec<Option<anyhow::Error>>> {
    let mut decoder = match wait_for_http_response(resp_body) {
        Ok(value) => value,
        Err(err) => return Err(same_err_for_all(n, to_storage_err(err))),
    };
    // dErrResp.DecodeMsg(decoder)
    let d_err_resp: DeleteVersionsErrsResp = match msgp_decode(&mut decoder) {
        Ok(value) => value,
        Err(err) => return Err((0..n).map(|_| Some(to_storage_err(anyhow::anyhow!("{err}")))).collect()),
    };
    Ok(d_err_resp)
}

// The versions of a DeleteVersions call as consecutive msgp objects.
pub(super) fn encode_versions(versions: &[FileInfoVersions]) -> Vec<u8> {
    // version.EncodeMsg(encoder): an encoder into a Vec does not fail
    versions.iter().fold(Vec::new(), |buffer, version| version.encode_msg(buffer))
}

// sameErrForAll answers every slot of a bulk call with the one failure that hit the whole call.
pub(super) fn same_err_for_all(n: usize, err: anyhow::Error) -> Vec<Option<anyhow::Error>> {
    let shared = s3lite_errkit::Shared::new(err);
    (0..n).map(|_| Some(shared.error())).collect()
}
