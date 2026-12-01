use super::*;
use crate::cmd::{new_peer_rest_client, PeerOfflineError, RESTORE_CAPABILITY_RPC};
use crate::internal::grid;
use crate::rpc_test_support::{ok, GridPair, TestHost, PEER, PEER_HOST};
use anyhow::Result;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

struct RestorePeer {
    key: Mutex<Option<String>>,
    replies: AtomicUsize,
    answer: Mutex<Answer>,
    cancel_on_connection_check: Mutex<Option<Ctx>>,
}

enum Answer {
    Version(&'static str),
    Reconnect,
    Disconnect,
    Error,
    WaitForCancellation,
}

impl RestorePeer {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            key: Mutex::new(Some("connection-1".into())), replies: AtomicUsize::new(0),
            answer: Mutex::new(Answer::Version(NATIVE_RESTORE_CAPABILITY)),
            cancel_on_connection_check: Mutex::new(None),
        })
    }
}

#[async_trait::async_trait]
impl RestoreCapabilityPeer for RestorePeer {
    fn restore_server(&self) -> String {
        PEER_HOST.into()
    }

    fn restore_connection(&self) -> (String, bool) {
        if let Some(ctx) = self.cancel_on_connection_check.lock().take() {
            ctx.cancel();
        }
        self.key.lock().clone().map_or_else(|| (String::new(), false), |key| (key, true))
    }

    async fn restore_capability(&self, ctx: &Ctx) -> Result<String> {
        self.replies.fetch_add(1, Ordering::Relaxed);
        match *self.answer.lock() {
            Answer::Version(version) => return Ok(version.into()),
            Answer::Reconnect => {
                *self.key.lock() = Some("connection-2".into());
                return Ok(NATIVE_RESTORE_CAPABILITY.into());
            }
            Answer::Disconnect => {
                *self.key.lock() = None;
                return Ok(NATIVE_RESTORE_CAPABILITY.into());
            }
            Answer::Error => anyhow::bail!("restore capability request failed"),
            Answer::WaitForCancellation => (),
        }
        ctx.cancelled().await;
        anyhow::bail!("restore capability request cancelled")
    }
}

fn gate() -> RestoreCapabilityGate {
    RestoreCapabilityGate { turn: tokio::sync::Semaphore::new(1), state: Mutex::new((None, Vec::new())) }
}

#[tokio::test]
async fn a_positive_restore_answer_is_reused_only_while_fresh_and_connected_to_the_same_peer() {
    let gate = gate();
    let peer = RestorePeer::new();
    let ctx = Ctx::background();
    gate.check(vec![peer.clone()], &ctx).await.unwrap();
    gate.check(vec![peer.clone()], &ctx).await.unwrap();
    assert_eq!(peer.replies.load(Ordering::Relaxed), 1);

    gate.state.lock().0 = Some(Instant::now() - RESTORE_CAPABILITY_TTL);
    gate.check(vec![peer.clone()], &ctx).await.unwrap();
    *peer.key.lock() = Some("connection-2".into());
    gate.check(vec![peer.clone()], &ctx).await.unwrap();
    assert_eq!(peer.replies.load(Ordering::Relaxed), 3);

    *peer.key.lock() = None;
    let result = gate.check(vec![peer.clone()], &ctx).await.unwrap_err();
    assert_eq!(result.downcast_ref::<NativeRestoreUnreachableError>().unwrap().server, PEER_HOST);
    assert!(result.to_string().contains(PEER_HOST));
    assert!(!gate.answer_is_fresh(&["connection-2".into()]));
    assert!(NativeRestoreUnreachableError::default().to_string().contains("a server of the cluster"));
}

#[tokio::test]
async fn old_versions_failed_requests_and_replaced_connections_cannot_authorize_restore() {
    let gate = gate();
    let peer = RestorePeer::new();
    let ctx = Ctx::background();
    for answer in [Answer::Version("1"), Answer::Error, Answer::Reconnect] {
        *peer.answer.lock() = answer;
        let error = gate.check(vec![peer.clone()], &ctx).await.unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&NativeRestoreError::NativeRestoreUnsupported));
        assert!(gate.state.lock().0.is_none());
    }
    *peer.answer.lock() = Answer::Version(NATIVE_RESTORE_CAPABILITY);
    gate.check(vec![peer.clone()], &ctx).await.unwrap();
    assert_eq!(peer.replies.load(Ordering::Relaxed), 4);
}

#[tokio::test]
async fn a_peer_that_goes_offline_after_replying_cannot_authorize_restore() {
    let gate = gate();
    let peer = RestorePeer::new();
    *peer.answer.lock() = Answer::Disconnect;

    let error = gate.check(vec![peer.clone()], &Ctx::background()).await.unwrap_err();
    assert_eq!(error.downcast_ref::<NativeRestoreUnreachableError>().unwrap().server, PEER_HOST);
    assert_eq!(peer.replies.load(Ordering::Relaxed), 1);
    assert!(!gate.answer_is_fresh(&["connection-1".into()]));
}

#[tokio::test(start_paused = true)]
async fn restore_deadline_covers_waiting_to_check_and_waiting_for_the_peer_reply() {
    let gate = gate();
    let peer = RestorePeer::new();
    let ctx = Ctx::background();
    let turn = gate.turn.acquire().await.unwrap();
    let error = gate.check(vec![peer.clone()], &ctx).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"));
    assert_eq!(peer.replies.load(Ordering::Relaxed), 0);
    drop(turn);

    *peer.answer.lock() = Answer::WaitForCancellation;
    let error = gate.check(vec![peer.clone()], &ctx).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"));
    assert_eq!(peer.replies.load(Ordering::Relaxed), 1);
    assert!(gate.state.lock().0.is_none());
}

#[tokio::test]
async fn cancelling_during_connection_checks_refuses_even_a_cached_restore_answer() {
    let gate = gate();
    let peer = RestorePeer::new();
    gate.check(vec![peer.clone()], &Ctx::background()).await.unwrap();
    let ctx = Ctx::background().child();
    *peer.cancel_on_connection_check.lock() = Some(ctx.clone());

    let error = gate.check(vec![peer.clone()], &ctx).await.unwrap_err();
    assert!(ctx.is_cancelled());
    assert!(error.to_string().contains("context deadline exceeded"));
    assert_eq!(peer.replies.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn the_restore_peer_reads_the_version_and_identifies_its_grid_connection() {
    let pair = GridPair::connected().await;
    RESTORE_CAPABILITY_RPC.register_handler(&pair.peer, Arc::new(|_| {
        ok(grid::new_mss_with(HashMap::from([(PEER_REST_RESTORE_CAPABILITY.into(), "2".into())])))
    }), &[]).unwrap();
    let host = Arc::new(TestHost { grid: pair.client.clone(), transport: None });
    let peer_host = crate::pkg::net::parse_host(PEER_HOST).unwrap();
    let make_peer = |grid_host| RestorePeerClient {
        peer_rest_client: Arc::new(new_peer_rest_client(&peer_host, grid_host, host.clone())),
    };
    let peer = make_peer(PEER);
    assert_eq!(peer.restore_server(), PEER_HOST);
    let (key, connected) = peer.restore_connection();
    assert!(connected && key.contains('/'));
    assert_eq!(peer.restore_capability(&pair.ctx).await.unwrap(), "2");

    let unknown = make_peer("http://unlisted-peer.example:9000");
    assert_eq!(unknown.restore_connection(), (String::new(), false));
    assert!(unknown.restore_capability(&pair.ctx).await.unwrap_err().is::<PeerOfflineError>());
}
