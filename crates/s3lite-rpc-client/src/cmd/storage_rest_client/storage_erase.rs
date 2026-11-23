use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, NsScannerOptions, NsScannerResp, STORAGE_REST_BITROT_ALGO,
    STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_GLOB, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS,
    STORAGE_REST_VERSION, STORAGE_REST_VERSION_ID, STORAGE_REST_VOLUME,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    FileInfo, FileInfoVersions, ListDirResult, MetadataHandlerParams, ObjectPartInfo, RawFileInfo,
    ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams, RenameOptions,
    RenamePartHandlerParams, StatInfo, UpdateMetadataOpts, VolInfo, WriteAllHandlerParams,
    new_rename_data_inline_handler_params,
};
use std::sync::{Arc, LazyLock};
use crate::internal::{cachevalue, grid, rest};
use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Result;
use s3lite_errkit::WireCode;
use std::time::Duration;
use parking_lot::{Mutex, RwLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, msgp_decode, to_storage_err};
use crate::cmd::storage_rest_client::storage_rest_client::StorageRESTClient;
use crate::cmd::storage_rest_client::msgp_reader::MsgpReader;

// moved down: shared by the local and the remote drive

// The health probe of a drive: the health call of a separate client (to avoid recursive calls), cut off after `timeout`;
// only a drive that answers "disk not found" is down.
fn storage_health_check(
    server_url: &url::Url,
    transport: Arc<dyn rest::RoundTripper>,
    host: &dyn RpcClientHost,
    timeout: Duration,
) -> Arc<dyn Fn() -> futures::future::BoxFuture<'static, bool> + Send + Sync> {
    let mut health_client = rest::new_client(server_url, transport, Some(Arc::from(host.cached_auth_token())));
    health_client.no_metrics = true;
    let health_client = Arc::new(health_client);
    Arc::new(move || -> futures::future::BoxFuture<'static, bool> {
        let (ctx, cancel) = context_with_timeout(&Ctx::background(), timeout);
        let hc = health_client.clone();
        Box::pin(async move {
            let _cancel = cancel; // cancelled (dropped) when the probe ends
            let (resp_body, error) = match hc.call(&ctx.to_token(), rest::RestCall::new(STORAGE_REST_METHOD_HEALTH, &HashMap::new())).await {
                Ok(body) => (Some(body), None),
                Err(error) => (None, Some(error)),
            };
            xhttp::drain_body(resp_body.map(|body| body as Box<dyn xioutil::IoReadCloser>));
            error.is_none_or(|inner| to_storage_err(inner).to_string() != StorageError::DiskNotFound.to_string())
        })
    })
}

// Returns a storage rest client.
pub fn new_storage_rest_client(endpoint: Endpoint, health_check: bool, gm: &grid::Manager, host: Arc<dyn RpcClientHost>) -> Result<StorageRESTClient> {
    let mut server_url = url::Url::parse(&format!("{}://{}", endpoint.scheme, endpoint.host))?;
    // path.Join(storageRESTPrefix, endpoint.Path, storageRESTVersion)
    server_url.set_path(&path_join(&[STORAGE_REST_PREFIX, endpoint.path.as_str(), STORAGE_REST_VERSION]));

    let transport: Arc<dyn rest::RoundTripper> = host.internode_transport().map(|transport| Arc::new(xhttp::RestAdapter(transport)) as Arc<dyn rest::RoundTripper>).ok_or_else(|| anyhow::anyhow!("internode transport is not initialized"))?;
    let mut rest_client = rest::new_client(&server_url, transport.clone(), Some(Arc::from(host.cached_auth_token())));
    if health_check {
        rest_client.health_check_fn = Some(storage_health_check(&server_url, transport, &*host, rest_client.health_check_timeout));
    }
    let conn = gm.connection(&endpoint.grid_host()).and_then(|connection| connection.subroute(&endpoint.path)).ok_or_else(|| {
        anyhow::anyhow!("unable to find connection for {} in targets: {:?}", endpoint.grid_host(), gm.targets())
    })?;
    let client = StorageRESTClient {
        endpoint: endpoint,
        rest_client: Arc::new(rest_client),
        grid_conn: Arc::new(conn),
        disk_id: Arc::new(RwLock::new(String::new())),
        disk_info_cache: cachevalue::new::<DiskInfo>(),
        host,
    };
    client.set_disk_id(EMPTY_DISK_ID.to_string());
    Ok(client)
}

// The StatInfo objects of a body, one after the other until its end; an object that is cut off is an error.
pub(super) fn decode_stat_infos(reader: &mut MsgpReader) -> Result<Vec<StatInfo>> {
    let mut stat = Vec::new();
    // io.EOF at the start of an object terminates the stream cleanly
    while (reader.position() as usize) < reader.get_ref().len() {
        stat.push(msgp_decode(reader)?); // st.DecodeMsg(rd)
    }
    Ok(stat)
}

// Lifetime erasure for the Box<dyn ..> parameters of the inherent WalkDir/CreateFile (Go has no borrow
// checker here). The callee only uses the box for the duration of the awaited call.
pub(crate) fn erase_writer_lifetime<'a>(w: &'a mut (dyn tokio::io::AsyncWrite + Unpin + Send)) -> Box<dyn tokio::io::AsyncWrite + Unpin + Send> {
    let boxed: Box<dyn tokio::io::AsyncWrite + Unpin + Send + 'a> = Box::new(w);
    // SAFETY(port): see above.
    unsafe { std::mem::transmute(boxed) }
}

pub(crate) fn erase_reader_lifetime<'a>(reader: &'a mut (dyn tokio::io::AsyncRead + Unpin + Send)) -> Box<dyn tokio::io::AsyncRead + Unpin + Send> {
    let boxed: Box<dyn tokio::io::AsyncRead + Unpin + Send + 'a> = Box::new(reader);
    // SAFETY(port): see above.
    unsafe { std::mem::transmute(boxed) }
}

// Writes the frames of the walk stream to `wr` until the stream is done.
pub(super) async fn write_frames(receiver: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>, wr: &mut (dyn tokio::io::AsyncWrite + Unpin + Send)) -> Result<()> {
    while let Some(inb) = receiver.recv().await {
        wr.write_all(&inb).await.map_err(anyhow::Error::from)?;
    }
    Ok(())
}
