

use std::collections::HashMap;
use crate::cmd::PEER_REST_RESTORE_CAPABILITY;
use s3lite_rpc_client::cmd::PeerOfflineError;
use s3lite_rpc_client::cmd::RESTORE_CAPABILITY_RPC;
use s3lite_grid::internal::grid;
use crate::cmd::IlmState;
use crate::cmd::NotifyState;
use std::sync::Arc;
use std::time::Duration;
use anyhow::Error;
use s3lite_rpc_client::cmd::PeerRESTClient;
use anyhow::Result;
use anyhow::anyhow;
use async_trait::async_trait;
use s3lite_ctx::Ctx;

// nativeRestoreCapability is the native restore protocol this server speaks.
pub(crate) const NATIVE_RESTORE_CAPABILITY: &str = "2";

// restoreCapabilityTTL bounds how long a positive answer is reused while
// no server reconnected.
pub(crate) const RESTORE_CAPABILITY_TTL: Duration = Duration::from_secs(10);

// restoreCapabilityTimeout bounds the question to each server.
pub(crate) const RESTORE_CAPABILITY_TIMEOUT: Duration = Duration::from_secs(5);

// nativeRestoreUnreachableError is errNativeRestorePeerUnreachable naming
// the server.
#[derive(Debug, Clone, Default)]
pub(crate) struct NativeRestoreUnreachableError {
    pub server: String,
}

impl NativeRestoreUnreachableError {
    pub fn error(&self) -> String {
        let server = if self.server.is_empty() { "a server of the cluster".to_string() } else { format!("server {}", self.server) };
        format!("native restore is unavailable: {server} is not reachable, so it cannot be shown to have stopped an older restore")
    }

}

impl std::fmt::Display for NativeRestoreUnreachableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for NativeRestoreUnreachableError {}

// restoreCapabilityPeer is another server of the cluster.
#[async_trait]
pub trait RestoreCapabilityPeer: Send + Sync {
    // restoreServer names the server, for messages; empty when unknown.
    fn restore_server(&self) -> String;
    // restoreConnection identifies the current connection to the server; it
    // changes when the server reconnects, as a restarted one does. ok is
    // false when the server is not connected.
    fn restore_connection(&self) -> (String, bool);
    async fn restore_capability(&self, ctx: &Ctx) -> Result<String>;
}

pub(crate) struct RestorePeerClient {
    pub peer_rest_client: Arc<PeerRESTClient>,
}

// restoreCapabilityGate decides whether native restore may run, caching a
// positive answer for restoreCapabilityTTL while the connections to all
// servers stay the same. A negative answer is not cached.
pub(crate) struct RestoreCapabilityGate {
    pub peers: Box<dyn Fn(&NotifyState) -> Vec<Arc<dyn RestoreCapabilityPeer>> + Send + Sync>,

    pub turn: tokio::sync::Semaphore, // one check at a time (chan struct{} of capacity 1)
    pub state: parking_lot::Mutex<(Option<std::time::Instant>, Vec<String>)>, // checked, keys
}

pub(crate) fn notification_restore_peers(notify: &NotifyState) -> Vec<Arc<dyn RestoreCapabilityPeer>> {
    let Some(sys) = notify.notification_sys.as_ref() else { return Vec::new() };
    sys.peer_clients().iter().map(|client| Arc::new(RestorePeerClient { peer_rest_client: client.clone() }) as Arc<dyn RestoreCapabilityPeer>).collect()
}

// nativeRestoreAvailable returns an error that wraps
// errNativeRestoreUnavailable, and says why, unless every other server of
// the cluster supports native restore.
pub async fn native_restore_available(ilm: &IlmState, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
    ilm.restore_capability.check(notify, ctx).await
}

/// The key of the current connection to each peer; a peer that is not connected is an error that names it.
pub(crate) fn connection_keys(peers: &[Arc<dyn RestoreCapabilityPeer>]) -> Result<Vec<String>> {
    peers
        .iter()
        .map(|peer| match peer.restore_connection() {
            (key, true) => Ok(key),
            (_, false) => Err(NativeRestoreUnreachableError { server: peer.restore_server() }.into()),
        })
        .collect()
}

/// Asks every peer, concurrently, whether it speaks the native restore protocol.
pub(crate) async fn ask_peers(peers: &[Arc<dyn RestoreCapabilityPeer>], ctx: &Ctx) -> Vec<bool> {
    let answers: Arc<parking_lot::Mutex<Vec<bool>>> = Arc::new(parking_lot::Mutex::new(vec![false; peers.len()]));
    let mut questions = Vec::new();
    for (peer_index, peer) in peers.iter().enumerate() {
        let (peer, ctx, answers) = (peer.clone(), ctx.clone(), answers.clone());
        questions.push(tokio::spawn(async move {
            let version = peer.restore_capability(&ctx).await;
            answers.lock()[peer_index] = version.is_ok_and(|version| version == NATIVE_RESTORE_CAPABILITY);
        }));
    }
    for question in questions {
        let _ = question.await;
    }
    let answers = answers.lock().clone();
    answers
}

impl RestoreCapabilityGate {
    /// Whether a positive answer for the same connections is still fresh.
    pub(crate) fn answer_is_fresh(&self, keys: &[String]) -> bool {
        let state = self.state.lock();
        state.0.is_some_and(|checked| checked.elapsed() < RESTORE_CAPABILITY_TTL && keys == state.1)
    }

    pub(crate) async fn check(&self, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
        // One deadline covers the wait for another check and the questions.
        let ctx = ctx.with_timeout(RESTORE_CAPABILITY_TIMEOUT);
        let deadline = ctx.clone();
        let _cancel = scopeguard::guard((), move |_| deadline.cancel());
        let ended = || -> Error { anyhow!("{}: {}", NativeRestoreError::NativeRestoreUnavailable, "context deadline exceeded") };
        let _permit = tokio::select! {
            permit = self.turn.acquire() => permit.unwrap(),
            _ = ctx.cancelled() => return Err(ended()),
        };

        // Read the connections only now: one may have changed while this check
        // waited for another. A server that is not connected is named.
        let peers = (self.peers)(notify);
        let keys = connection_keys(&peers).inspect_err(|_| *self.state.lock() = (None, Vec::new()))?;
        if ctx.is_cancelled() {
            return Err(ended());
        }
        if self.answer_is_fresh(&keys) {
            return Ok(());
        }
        *self.state.lock() = (None, Vec::new());
        let answers = ask_peers(&peers, &ctx).await;
        // An answer counts only for the connection it was asked on: a server
        // that reconnected meanwhile may be another binary.
        let keys_after = connection_keys(&peers)?;
        if ctx.is_cancelled() {
            return Err(ended());
        }
        if keys != keys_after || answers.contains(&false) {
            return Err(anyhow::Error::new(NativeRestoreError::NativeRestoreUnsupported));
        }
        *self.state.lock() = (Some(std::time::Instant::now()), keys);
        Ok(())
    }
}

// Why a native restore is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum NativeRestoreError {
    /// errNativeRestoreUnavailable is the refusal of a native restore. The gate
    /// returns an error that wraps it and names the reason, so that an operator
    /// looks for a server that is not connected, not for an older binary.
    /// TODO(port): fmt.Errorf("%w ...") wrapping is flattened into messages (errors::Is on the sentinel matches by message prefix only).
    #[error("native restore is unavailable")]
    NativeRestoreUnavailable,
    /// errNativeRestoreUnsupported: a server of the cluster does not report
    /// this protocol, as an older server does not, or reconnected while it
    /// was asked, so its answer does not count.
    #[error("native restore is unavailable during a rolling upgrade: not every server of the cluster supports it yet")]
    NativeRestoreUnsupported,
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
