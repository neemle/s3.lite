//! PORT OF go-src/cmd/restore-capability.go (235 lines)
#![warn(unused_must_use)]
use std::collections::HashMap;
use s3lite_service_core::cmd::NATIVE_RESTORE_CAPABILITY;
use s3lite_rpc_client::cmd::PeerOfflineError;
use s3lite_rpc_client::cmd::RESTORE_CAPABILITY_RPC;
use s3lite_service_core::cmd::RestoreCapabilityPeer;
use s3lite_service_core::cmd::RestorePeerClient;
use s3lite_service_core::cmd::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;

// Native restore is a protocol among the servers of a cluster
// (restore-stage.go): the restore lock of a version and the attempt that its
// ongoing marker names (restore-attempt.go) say which worker owns the
// restore, the copy is staged in the tmp volume and published under the
// object lock by a commit that checks the attempt again, and a superseded
// attempt writes nothing. A server that predates this protocol does not
// follow it: it would run its own restore of the same version, under other
// locks or none, and write it in its own way.
//
// Native restore therefore runs only while every server of the cluster
// positively reports that it speaks this protocol. A server that does not
// answer, or does not know the question, as an older server does not,
// blocks it: a server that is not reachable now is not proven stopped, and
// it may still be running an older restore.


pub const PEER_REST_RESTORE_CAPABILITY: &str = "restore";





// restoreCapabilityHandler answers the question on this server.
pub fn restore_capability_handler(_: &mut grid::MSS) -> (grid::MSS, Option<grid::RemoteErr>) {
    (grid::new_mss_with(HashMap::from([(PEER_REST_RESTORE_CAPABILITY.to_string(), NATIVE_RESTORE_CAPABILITY.to_string())])), None)
}



#[async_trait]
impl RestoreCapabilityPeer for RestorePeerClient {
    fn restore_server(&self) -> String {
        self.peer_rest_client.host.string()
    }

    fn restore_connection(&self) -> (String, bool) {
        let connection = (self.peer_rest_client.grid_conn)();
        let Some(connection) = connection else { return (String::new(), false) };
        let state = connection.stats();
        if state.connected == 0 {
            return (String::new(), false);
        }
        // Keys are compared by the position of their server.
        let nanos = state.last_connect_time.duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos() as i64);
        (format!("{}/{}", nanos, state.reconnect_count), true)
    }

    async fn restore_capability(&self, ctx: &Ctx) -> Result<String> {
        let connection = (self.peer_rest_client.grid_conn)();
        let Some(connection) = connection else { return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)) };
        let response = RESTORE_CAPABILITY_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                Some(&*connection as &dyn grid::Requester),
                grid::new_mss(),
            )
            .await?;
        Ok(response.get_value(PEER_REST_RESTORE_CAPABILITY))
    }
}




// nativeRestoreAvailable returns an error that wraps
// errNativeRestoreUnavailable, and says why, unless every other server of
// the cluster supports native restore.
pub async fn native_restore_available(ilm: &IlmState, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
    ilm.restore_capability.check(notify, ctx).await
}





#[cfg(test)]
pub mod tests;
