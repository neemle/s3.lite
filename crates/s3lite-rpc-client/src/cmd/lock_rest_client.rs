//! PORT OF go-src/cmd/lock-rest-client.go (111 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use tokio_util::sync::CancellationToken;
use std::sync::LazyLock;

use crate::internal::dsync;
use crate::internal::grid;

// lockRESTClient is authenticable lock REST client
pub struct lockRESTClient {
    pub connection: Option<Arc<grid::Connection>>,
}

impl lockRESTClient {
    // IsOnline - returns whether REST client failed to connect or not.
    pub fn IsOnline(&self) -> bool {
        self.connection.as_ref().map_or(false, |c| c.State() == grid::StateConnected)
    }

    // Not a local locker
    pub fn IsLocal(&self) -> bool {
        false
    }

    // Close - marks the client as closed.
    pub fn Close(&self) -> Result<()> {
        Ok(())
    }

    // String - returns the remote host of the connection.
    pub fn String(&self) -> String {
        self.connection.as_ref().map_or_else(String::new, |c| c.Remote.clone())
    }

    pub async fn call(&self, ctx: CancellationToken, h: &grid::SingleHandler<dsync::LockArgs, dsync::LockResp>, args: dsync::LockArgs) -> Result<bool> {
        let gctx = grid::Ctx::from(ctx);
        let r = h.Call(gctx, self.connection.as_deref().map(|c| c as &dyn grid::Requester), args).await?;
        let mut ok = r.Code == dsync::RespOK;
        let mut err: Result<bool> = Ok(ok);
        match r.Code {
            dsync::RespLockConflict | dsync::RespLockNotFound | dsync::RespOK => {
                // no error
            }
            dsync::RespLockNotInitialized => {
                err = Err(LockError::NotInitialized.into());
            }
            _ => {
                err = Err(anyhow!("{}", r.Err));
            }
        }
        h.PutResponse(r);
        err
    }

    // RLock calls read lock REST API.
    pub async fn RLock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCRLock, args).await
    }

    // Lock calls lock REST API.
    pub async fn Lock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCLock, args).await
    }

    // RUnlock calls read unlock REST API.
    pub async fn RUnlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCRUnlock, args).await
    }

    // Refresh calls Refresh REST API.
    pub async fn Refresh(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCRefresh, args).await
    }

    // Unlock calls write unlock RPC.
    pub async fn Unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCUnlock, args).await
    }

    // ForceUnlock calls force unlock handler to forcibly unlock an active lock.
    pub async fn ForceUnlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        self.call(ctx, &lockRPCForceUnlock, args).await
    }
}

#[async_trait::async_trait]
impl dsync::NetLocker for lockRESTClient {
    async fn RLock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::RLock(self, ctx, args).await
    }
    async fn Lock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::Lock(self, ctx, args).await
    }
    async fn RUnlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::RUnlock(self, ctx, args).await
    }
    async fn Unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::Unlock(self, ctx, args).await
    }
    async fn Refresh(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::Refresh(self, ctx, args).await
    }
    async fn ForceUnlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        lockRESTClient::ForceUnlock(self, ctx, args).await
    }
    fn String(&self) -> String {
        lockRESTClient::String(self)
    }
    fn Close(&self) -> Result<()> {
        lockRESTClient::Close(self)
    }
    fn IsOnline(&self) -> bool {
        lockRESTClient::IsOnline(self)
    }
    fn IsLocal(&self) -> bool {
        false
    }
}

// Returns a lock rest client.
pub fn newlockRESTClient(ep: Endpoint, host: &dyn RpcClientHost) -> lockRESTClient {
    lockRESTClient { connection: host.lock_grid().and_then(|gm| gm.Connection(&ep.GridHost())) }
}

// Static lock handlers.
// All have the same signature.
pub static lockRPCForceUnlock: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockForceUnlock));
pub static lockRPCRefresh: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockRefresh));
pub static lockRPCLock: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockLock));
pub static lockRPCUnlock: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockUnlock));
pub static lockRPCRLock: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockRLock));
pub static lockRPCRUnlock: LazyLock<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = LazyLock::new(|| newLockHandler(grid::HandlerLockRUnlock));

pub fn newLockHandler(h: grid::HandlerID) -> grid::SingleHandler<dsync::LockArgs, dsync::LockResp> {
    grid::NewSingleHandler::<dsync::LockArgs, dsync::LockResp>(h, Arc::new(|| dsync::LockArgs::default()), Arc::new(|| dsync::LockResp::default()))
}
