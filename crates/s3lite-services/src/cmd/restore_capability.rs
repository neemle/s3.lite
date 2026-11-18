//! PORT OF go-src/cmd/restore-capability.go (235 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use crate::internal::grid;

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

// nativeRestoreCapability is the native restore protocol this server speaks.
pub(crate) const NATIVE_RESTORE_CAPABILITY: &str = "2";

pub(crate) const PEER_REST_RESTORE_CAPABILITY: &str = "restore";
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
        let e = self;
        let mut server = "a server of the cluster".to_string();
        if !e.server.is_empty() {
            server = "server ".to_string() + &e.server;
        }
        format!("native restore is unavailable: {server} is not reachable, so it cannot be shown to have stopped an older restore")
    }

}

impl std::fmt::Display for NativeRestoreUnreachableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for NativeRestoreUnreachableError {}

// restoreCapabilityHandler answers the question on this server.
pub fn restore_capability_handler(_: &mut grid::MSS) -> (grid::MSS, Option<grid::RemoteErr>) {
    (grid::new_mss_with(HashMap::from([(PEER_REST_RESTORE_CAPABILITY.to_string(), NATIVE_RESTORE_CAPABILITY.to_string())])), None)
}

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
    pub peer_rest_client: Option<Arc<PeerRESTClient>>,
}

#[async_trait]
impl RestoreCapabilityPeer for RestorePeerClient {
    fn restore_server(&self) -> String {
        let c = self;
        c.peer_rest_client.as_ref().map_or_default(|p| p.host.string())
    }

    fn restore_connection(&self) -> (String, bool) {
        let c = self;
        let Some(p) = &c.peer_rest_client else { return (String::new(), false) };
        let connection = (p.grid_conn)();
        let Some(connection) = connection else { return (String::new(), false) };
        let state = connection.stats();
        if state.connected == 0 {
            return (String::new(), false);
        }
        // Keys are compared by the position of their server.
        let nanos = state.last_connect_time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        (format!("{}/{}", nanos, state.reconnect_count), true)
    }

    async fn restore_capability(&self, ctx: &Ctx) -> Result<String> {
        let c = self;
        let p = c.peer_rest_client.as_ref().unwrap();
        let connection = (p.grid_conn)();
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
    let mut peers: Vec<Arc<dyn RestoreCapabilityPeer>> = Vec::with_capacity(sys.peer_clients.len());
    for client in sys.peer_clients.iter() {
        peers.push(Arc::new(RestorePeerClient { peer_rest_client: client.clone() }));
    }
    peers
}

// nativeRestoreAvailable returns an error that wraps
// errNativeRestoreUnavailable, and says why, unless every other server of
// the cluster supports native restore.
pub async fn native_restore_available(ilm: &IlmState, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
    ilm.restore_capability.check(notify, ctx).await
}

impl RestoreCapabilityGate {
    pub async fn check(&self, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
        let g = self;
        // One deadline covers the wait for another check and the questions.
        let ctx = ctx.with_timeout(RESTORE_CAPABILITY_TIMEOUT); let cancel = ctx.clone();
        // defer cancel()
        let ended = |_ctx: &Ctx| -> Error { anyhow!("{}: {}", NativeRestoreError::NativeRestoreUnavailable, "context deadline exceeded") };
        let _permit = tokio::select! {
            p = g.turn.acquire() => p.unwrap(),
            _ = ctx.cancelled() => {
                cancel.cancel();
                return Err(ended(&ctx));
            }
        };

        // Read the connections only now: one may have changed while this check
        // waited for another. A server that is not connected is named.
        let peers = (g.peers)(notify);
        let connections = || -> Result<Vec<String>> {
            let mut keys: Vec<String> = vec![String::new(); peers.len()];
            for (i, p) in peers.iter().enumerate() {
                let (key, ok) = p.restore_connection();
                if !ok {
                    return Err(NativeRestoreUnreachableError { server: p.restore_server() }.into());
                }
                keys[i] = key;
            }
            Ok(keys)
        };
        let keys = match connections() {
            Err(err) => {
                *g.state.lock() = (None, Vec::new());
                cancel.cancel();
                return Err(err);
            }
            Ok(k) => k,
        };
        if ctx.is_cancelled() {
            cancel.cancel();
            return Err(ended(&ctx));
        }
        {
            let st = g.state.lock();
            if let Some(checked) = st.0
                && checked.elapsed() < RESTORE_CAPABILITY_TTL && keys == st.1 {
                    cancel.cancel();
                    return Ok(());
                }
        }
        *g.state.lock() = (None, Vec::new());
        let answers: Arc<parking_lot::Mutex<Vec<bool>>> = Arc::new(parking_lot::Mutex::new(vec![false; peers.len()]));
        let mut wg = Vec::new();
        for (i, p) in peers.iter().enumerate() {
            let p = p.clone();
            let ctx = ctx.clone();
            let answers = answers.clone();
            wg.push(tokio::spawn(async move {
                let version = p.restore_capability(&ctx).await;
                answers.lock()[i] = version.is_ok_and(|v| v == NATIVE_RESTORE_CAPABILITY);
            }));
        }
        for h in wg {
            let _ = h.await;
        }
        let answers = answers.lock().clone();
        // An answer counts only for the connection it was asked on: a server
        // that reconnected meanwhile may be another binary.
        let after = connections();
        match after {
            Err(err) => {
                cancel.cancel();
                return Err(err);
            }
            Ok(after) => {
                if ctx.is_cancelled() {
                    cancel.cancel();
                    return Err(ended(&ctx));
                } else if keys != after || answers.contains(&false) {
                    cancel.cancel();
                    return Err(anyhow::Error::new(NativeRestoreError::NativeRestoreUnsupported));
                }
            }
        }
        *g.state.lock() = (Some(std::time::Instant::now()), keys);
        cancel.cancel();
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
