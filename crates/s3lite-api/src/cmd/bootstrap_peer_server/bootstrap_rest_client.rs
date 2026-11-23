use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::bootstrap_peer_server::server_system_config::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::constants::SERVER_VERIFY_HANDLER;

// client to talk to bootstrap NEndpoints.
pub(crate) struct BootstrapRESTClient {
    pub grid_conn: Arc<grid::Connection>,
}

impl BootstrapRESTClient {
// Verify function verifies the server config.
    pub async fn verify(&self, app: &AppState, ctx: &Ctx, src_cfg: &ServerSystemConfig) -> Result<()> {
        if app.infra.object_layer().is_some() {
            return Ok(());
        }

        let recv_cfg = SERVER_VERIFY_HANDLER
            .call(ctx.clone(), Some(&*self.grid_conn as &dyn grid::Requester), grid::new_mss())
            .await?;
        // We do not need the response after returning.
        let res = src_cfg.diff(&recv_cfg);
        SERVER_VERIFY_HANDLER.put_response(recv_cfg);
        res
    }

// Stringer provides a canonicalized representation of node.
    pub fn string(&self) -> String {
        self.grid_conn.string()
    }
}

impl std::fmt::Display for BootstrapRESTClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
