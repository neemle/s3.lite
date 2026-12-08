use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use s3lite_rpc_proto::cmd::{
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_PREFIX,
    STORAGE_REST_VERSION,
};
use s3lite_types::cmd::{
    DiskInfo, StatInfo,
};
use std::sync::Arc;
use crate::internal::{cachevalue, grid, rest};
use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::Result;
use std::time::Duration;
use parking_lot::RwLock;
use tokio::io::AsyncWriteExt;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::misc::EMPTY_DISK_ID;
use crate::cmd::storage_rest_client::restore_msgp::{context_with_timeout, msgp_decode, to_storage_err};
use crate::cmd::storage_rest_client::StorageRESTClient;
use crate::cmd::storage_rest_client::MsgpReader;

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
    server_url.set_path(&path_join(&[STORAGE_REST_PREFIX.get(), endpoint.path.as_str(), STORAGE_REST_VERSION]));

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

// Lifetime erasure for the Box<dyn ..> parameters of the inherent WalkDir/CreateFile (the reference
// has no borrow checker here). The callee only uses the box for the duration of the awaited call.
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
