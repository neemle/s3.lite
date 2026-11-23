//! PORT OF go-src/cmd/lock-rest-client.go (111 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use async_trait::async_trait;
use crate::env::RpcClientHost;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_proto::cmd::LockError;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;

use tokio_util::sync::CancellationToken;
use std::sync::LazyLock;

use crate::internal::dsync;
use crate::internal::grid;

// lockRESTClient is authenticable lock REST client
pub struct LockRESTClient {
    pub connection: Option<Arc<grid::Connection>>,
}

impl LockRESTClient {
    // IsOnline - returns whether REST client failed to connect or not.
    pub fn is_online(&self) -> bool {
        self.connection.as_ref().is_some_and(|connection| connection.state() == grid::STATE_CONNECTED)
    }

    // Not a local locker
    pub fn is_local(&self) -> bool {
        false
    }

    // Close - marks the client as closed.
    pub fn close(&self) -> Result<()> {
        Ok(())
    }

    // String - returns the remote host of the connection.
    pub fn string(&self) -> String {
        self.connection.as_ref().map_or_else(String::new, |connection| connection.remote_host.clone())
    }

    pub async fn call(&self, ctx: CancellationToken, handler: &grid::SingleHandler<dsync::LockArgs, dsync::LockResp>, args: dsync::LockArgs) -> Result<bool> {
        let gctx = grid::Ctx::from(ctx);
        let result = handler.call(gctx, self.connection.as_deref().map(|connection| connection as &dyn grid::Requester), args).await?;
        let ok = result.code == dsync::RESP_OK;
        let mut error: Result<bool> = Ok(ok);
        match result.code {
            dsync::RESP_LOCK_CONFLICT | dsync::RESP_LOCK_NOT_FOUND | dsync::RESP_OK => {
                // no error
            }
            dsync::RESP_LOCK_NOT_INITIALIZED => {
                error = Err(LockError::NotInitialized.into());
            }
            _ => {
                error = Err(anyhow!("{}", result.err));
            }
        }
        handler.put_response(result);
        error
    }

    // RLock calls read lock REST API.
    pub async fn r_lock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPCR_LOCK, args).await
    }

    // Lock calls lock REST API.
    pub async fn lock_exclusive(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPC_LOCK, args).await
    }

    // RUnlock calls read unlock REST API.
    pub async fn r_unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPCR_UNLOCK, args).await
    }

    // Refresh calls Refresh REST API.
    pub async fn refresh(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPC_REFRESH, args).await
    }

    // Unlock calls write unlock RPC.
    pub async fn unlock_exclusive(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPC_UNLOCK, args).await
    }

    // ForceUnlock calls force unlock handler to forcibly unlock an active lock.
    pub async fn force_unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &LOCK_RPC_FORCE_UNLOCK, args).await
    }
}

#[async_trait::async_trait]
impl dsync::NetLocker for LockRESTClient {
    async fn r_lock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::r_lock(self, ctx, args).await
    }
    async fn lock_exclusive(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::lock_exclusive(self, ctx, args).await
    }
    async fn r_unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::r_unlock(self, ctx, args).await
    }
    async fn unlock_exclusive(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::unlock_exclusive(self, ctx, args).await
    }
    async fn refresh(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::refresh(self, ctx, args).await
    }
    async fn force_unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        LockRESTClient::force_unlock(self, ctx, args).await
    }
    fn string(&self) -> String {
        LockRESTClient::string(self)
    }
    fn close(&self) -> Result<()> {
        LockRESTClient::close(self)
    }
    fn is_online(&self) -> bool {
        LockRESTClient::is_online(self)
    }
    fn is_local(&self) -> bool {
        false
    }
}

// Returns a lock rest client.
pub fn newlock_rest_client(ep: Endpoint, host: &dyn RpcClientHost) -> LockRESTClient {
    LockRESTClient { connection: host.lock_grid().and_then(|gm| gm.connection(&ep.grid_host())) }
}

// Static lock handlers.
// All have the same signature.
pub static LOCK_RPC_FORCE_UNLOCK: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_FORCE_UNLOCK));
pub static LOCK_RPC_REFRESH: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_REFRESH));
pub static LOCK_RPC_LOCK: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_LOCK));
pub static LOCK_RPC_UNLOCK: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_UNLOCK));
pub static LOCK_RPCR_LOCK: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_R_LOCK));
pub static LOCK_RPCR_UNLOCK: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| new_lock_handler(grid::HANDLER_LOCK_R_UNLOCK));

pub(crate) fn new_lock_handler(handler_id: grid::HandlerID) -> grid::SingleHandler<dsync::LockArgs, dsync::LockResp> {
    grid::new_single_handler::<dsync::LockArgs, dsync::LockResp>(handler_id, Arc::new(dsync::LockArgs::default), Arc::new(dsync::LockResp::default))
}
