//! PORT OF go-src/cmd/restore-capability.go (235 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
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
pub const nativeRestoreCapability: &str = "2";

pub const peerRESTRestoreCapability: &str = "restore";
// restoreCapabilityTTL bounds how long a positive answer is reused while
// no server reconnected.
pub const restoreCapabilityTTL: Duration = Duration::from_secs(10);
// restoreCapabilityTimeout bounds the question to each server.
pub const restoreCapabilityTimeout: Duration = Duration::from_secs(5);

// nativeRestoreUnreachableError is errNativeRestorePeerUnreachable naming
// the server.
#[derive(Debug, Clone, Default)]
pub struct nativeRestoreUnreachableError {
    pub server: String,
}

impl nativeRestoreUnreachableError {
    pub fn Error(&self) -> String {
        let e = self;
        let mut server = "a server of the cluster".to_string();
        if e.server != "" {
            server = "server ".to_string() + &e.server;
        }
        format!("native restore is unavailable: {} is not reachable, so it cannot be shown to have stopped an older restore", server)
    }

    pub fn Unwrap(&self) -> &Error {
        static PEER_UNREACHABLE: std::sync::LazyLock<Error> =
            std::sync::LazyLock::new(|| anyhow::Error::new(NativeRestoreError::NativeRestorePeerUnreachable));
        &PEER_UNREACHABLE
    }
}

impl std::fmt::Display for nativeRestoreUnreachableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for nativeRestoreUnreachableError {}

// restoreCapabilityHandler answers the question on this server.
pub fn restoreCapabilityHandler(_: &mut grid::MSS) -> (grid::MSS, Option<grid::RemoteErr>) {
    (grid::NewMSSWith(HashMap::from([(peerRESTRestoreCapability.to_string(), nativeRestoreCapability.to_string())])), None)
}

// restoreCapabilityPeer is another server of the cluster.
#[async_trait]
pub trait restoreCapabilityPeer: Send + Sync {
    // restoreServer names the server, for messages; empty when unknown.
    fn restoreServer(&self) -> String;
    // restoreConnection identifies the current connection to the server; it
    // changes when the server reconnects, as a restarted one does. ok is
    // false when the server is not connected.
    fn restoreConnection(&self) -> (String, bool);
    async fn restoreCapability(&self, ctx: &Ctx) -> Result<String>;
}

pub struct restorePeerClient {
    pub peerRESTClient: Option<Arc<peerRESTClient>>,
}

#[async_trait]
impl restoreCapabilityPeer for restorePeerClient {
    fn restoreServer(&self) -> String {
        let c = self;
        match &c.peerRESTClient {
            None => String::new(),
            Some(p) => p.host.String(),
        }
    }

    fn restoreConnection(&self) -> (String, bool) {
        let c = self;
        let p = match &c.peerRESTClient {
            None => return (String::new(), false),
            Some(p) => p,
        };
        let conn = (p.gridConn)();
        let conn = match conn {
            None => return (String::new(), false),
            Some(conn) => conn,
        };
        let st = conn.Stats();
        if st.Connected == 0 {
            return (String::new(), false);
        }
        // Keys are compared by the position of their server.
        let nanos = st.LastConnectTime.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0);
        (format!("{}/{}", nanos, st.ReconnectCount), true)
    }

    async fn restoreCapability(&self, ctx: &Ctx) -> Result<String> {
        let c = self;
        let p = c.peerRESTClient.as_ref().unwrap();
        let conn = (p.gridConn)();
        let conn = match conn {
            None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
            Some(conn) => conn,
        };
        let resp = restoreCapabilityRPC
            .Call(
                grid::Ctx::from(ctx.to_token().clone()),
                Some(&*conn as &dyn grid::Requester),
                grid::NewMSS(),
            )
            .await?;
        Ok(resp.Get(peerRESTRestoreCapability))
    }
}

// restoreCapabilityGate decides whether native restore may run, caching a
// positive answer for restoreCapabilityTTL while the connections to all
// servers stay the same. A negative answer is not cached.
pub struct restoreCapabilityGate {
    pub peers: Box<dyn Fn() -> Vec<Arc<dyn restoreCapabilityPeer>> + Send + Sync>,

    pub turn: tokio::sync::Semaphore, // one check at a time (chan struct{} of capacity 1)
    pub state: parking_lot::Mutex<(Option<std::time::Instant>, Vec<String>)>, // checked, keys
}

pub static globalRestoreCapability: Lazy<restoreCapabilityGate> = Lazy::new(|| restoreCapabilityGate {
    peers: Box::new(notificationRestorePeers),
    turn: tokio::sync::Semaphore::new(1),
    state: parking_lot::Mutex::new((None, Vec::new())),
});

pub fn notificationRestorePeers() -> Vec<Arc<dyn restoreCapabilityPeer>> {
    let sys = match app().notify.notification_sys.as_ref() {
        None => return Vec::new(),
        Some(s) => s,
    };
    let mut peers: Vec<Arc<dyn restoreCapabilityPeer>> = Vec::with_capacity(sys.peerClients.len());
    for client in sys.peerClients.iter() {
        peers.push(Arc::new(restorePeerClient { peerRESTClient: client.clone() }));
    }
    peers
}

// nativeRestoreAvailable returns an error that wraps
// errNativeRestoreUnavailable, and says why, unless every other server of
// the cluster supports native restore.
pub async fn nativeRestoreAvailable(ctx: &Ctx) -> Result<()> {
    globalRestoreCapability.check(ctx).await
}

impl restoreCapabilityGate {
    pub async fn check(&self, ctx: &Ctx) -> Result<()> {
        let g = self;
        // One deadline covers the wait for another check and the questions.
        let ctx = ctx.with_timeout(restoreCapabilityTimeout); let cancel = ctx.clone();
        // defer cancel()
        let ended = |ctx: &Ctx| -> Error { anyhow!("{}: {}", NativeRestoreError::NativeRestoreUnavailable, "context deadline exceeded") };
        let _permit = tokio::select! {
            p = g.turn.acquire() => p.unwrap(),
            _ = ctx.cancelled() => {
                cancel.cancel();
                return Err(ended(&ctx));
            }
        };

        // Read the connections only now: one may have changed while this check
        // waited for another. A server that is not connected is named.
        let peers = (g.peers)();
        let connections = || -> Result<Vec<String>> {
            let mut keys: Vec<String> = vec![String::new(); peers.len()];
            for (i, p) in peers.iter().enumerate() {
                let (key, ok) = p.restoreConnection();
                if !ok {
                    return Err(nativeRestoreUnreachableError { server: p.restoreServer() }.into());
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
            if let Some(checked) = st.0 {
                if checked.elapsed() < restoreCapabilityTTL && keys == st.1 {
                    cancel.cancel();
                    return Ok(());
                }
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
                let version = p.restoreCapability(&ctx).await;
                answers.lock()[i] = match version {
                    Ok(v) => v == nativeRestoreCapability,
                    Err(_) => false,
                };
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
pub enum NativeRestoreError {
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
    /// errNativeRestorePeerUnreachable: a server of the cluster is not
    /// connected. nativeRestoreUnreachableError names it.
    #[error("native restore is unavailable: a server of the cluster is not reachable")]
    NativeRestorePeerUnreachable,
}
