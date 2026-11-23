//! The gate of native restore: every other server of the cluster must answer that it speaks the protocol, on the connection
//! it was asked on, before a restore may start.
use super::*;
use crate::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use crate::cmd::NATIVE_RESTORE_CAPABILITY;
use crate::cmd::NativeRestoreError;
use crate::cmd::NativeRestoreUnreachableError;
use crate::cmd::PEER_REST_RESTORE_CAPABILITY;
use s3lite_rpc_client::cmd::PeerOfflineError;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_rpc_client::cmd::RESTORE_CAPABILITY_RPC;
use crate::cmd::RESTORE_CAPABILITY_TTL;
use crate::cmd::RestoreCapabilityGate;
use crate::cmd::RestoreCapabilityPeer;
use crate::cmd::RestorePeerClient;
use anyhow::Result;
use anyhow::anyhow;
use crate::cmd::native_restore_available;
use crate::cmd::notification_restore_peers;
use crate::cmd::restore_capability_handler;
use crate::cmd::rpc_host_of;
use s3lite_grid::internal::grid::{TestGrid, setup_test_grid};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A server of the cluster that the test scripts: its connection, its answer and what happens while it is asked.
struct ScriptedPeer {
    name: String,
    connection: parking_lot::Mutex<(String, bool)>,
    answer: parking_lot::Mutex<Option<String>>,
    asked: AtomicUsize,
    hangs: AtomicBool,
    on_ask: Option<Box<dyn Fn(&ScriptedPeer) + Send + Sync>>,
    on_connection_read: Option<Box<dyn Fn() + Send + Sync>>,
}

impl ScriptedPeer {
    fn answering(name: &str, answer: Option<&str>) -> ScriptedPeer {
        ScriptedPeer {
            name: name.to_string(),
            connection: parking_lot::Mutex::new(("connection-1".to_string(), true)),
            answer: parking_lot::Mutex::new(answer.map(ToString::to_string)),
            asked: AtomicUsize::new(0),
            hangs: AtomicBool::new(false),
            on_ask: None,
            on_connection_read: None,
        }
    }

    fn supporting(name: &str) -> ScriptedPeer {
        ScriptedPeer::answering(name, Some(NATIVE_RESTORE_CAPABILITY))
    }

    fn reconnect(&self) {
        self.connection.lock().0 = "connection-2".to_string();
    }
}

#[async_trait]
impl RestoreCapabilityPeer for ScriptedPeer {
    fn restore_server(&self) -> String {
        self.name.clone()
    }

    fn restore_connection(&self) -> (String, bool) {
        if let Some(hook) = &self.on_connection_read {
            hook();
        }
        self.connection.lock().clone()
    }

    async fn restore_capability(&self, ctx: &Ctx) -> Result<String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = &self.on_ask {
            hook(self);
        }
        if self.hangs.load(Ordering::SeqCst) {
            ctx.cancelled().await;
            return Err(anyhow!("the question was cancelled"));
        }
        self.answer.lock().clone().ok_or_else(|| anyhow!("unknown question"))
    }
}

/// A gate and the servers it is asked about.
struct ScriptedGate {
    gate: RestoreCapabilityGate,
    peers: Vec<Arc<dyn RestoreCapabilityPeer>>,
}

impl ScriptedGate {
    async fn check(&self, ctx: &Ctx) -> Result<()> {
        self.gate.check(self.peers.clone(), ctx).await
    }
}

fn gate_over(peers: Vec<Arc<ScriptedPeer>>) -> ScriptedGate {
    let listed: Vec<Arc<dyn RestoreCapabilityPeer>> = peers.into_iter().map(|peer| peer as Arc<dyn RestoreCapabilityPeer>).collect();
    ScriptedGate {
        gate: RestoreCapabilityGate { turn: tokio::sync::Semaphore::new(1), state: parking_lot::Mutex::new((None, Vec::new())) },
        peers: listed,
    }
}

async fn check(gate: &ScriptedGate) -> Result<()> {
    gate.check(&Ctx::background()).await
}

#[test]
fn a_server_answers_the_question_with_its_protocol_version() {
    let (reply, error) = restore_capability_handler(&mut grid::new_mss());
    assert!(error.is_none());
    assert_eq!(reply.get_value(PEER_REST_RESTORE_CAPABILITY), NATIVE_RESTORE_CAPABILITY);
}

#[test]
fn the_refusals_name_what_blocks_native_restore() {
    let named = NativeRestoreUnreachableError { server: "node2:9000".to_string() }.to_string();
    assert!(named.contains("server node2:9000 is not reachable"), "{named}");
    let unnamed = NativeRestoreUnreachableError::default().to_string();
    assert!(unnamed.contains("a server of the cluster is not reachable"), "{unnamed}");
    assert!(NativeRestoreError::NativeRestoreUnsupported.to_string().contains("rolling upgrade"));
}

#[tokio::test]
async fn a_cluster_of_one_server_needs_no_answers() {
    let state = AppState::new();
    assert!(notification_restore_peers(&state.notify).is_empty());
    native_restore_available(&state.ilm, &state.notify, &Ctx::background()).await.expect("no other server");
}

#[tokio::test]
async fn every_server_that_speaks_the_protocol_lets_native_restore_run() {
    let peers = vec![Arc::new(ScriptedPeer::supporting("a")), Arc::new(ScriptedPeer::supporting("b"))];
    let gate = gate_over(peers.clone());
    check(&gate).await.expect("all support it");
    assert!(peers.iter().all(|peer| peer.asked.load(Ordering::SeqCst) == 1));
}

#[tokio::test]
async fn a_positive_answer_is_reused_while_the_connections_stay_the_same() {
    let peer = Arc::new(ScriptedPeer::supporting("a"));
    let gate = gate_over(vec![peer.clone()]);
    check(&gate).await.unwrap();
    check(&gate).await.unwrap();
    assert_eq!(peer.asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_answer_older_than_its_lifetime_or_for_another_connection_is_asked_again() {
    let peer = Arc::new(ScriptedPeer::supporting("a"));
    let gate = gate_over(vec![peer.clone()]);
    check(&gate).await.unwrap();
    let stale = std::time::Instant::now().checked_sub(RESTORE_CAPABILITY_TTL + Duration::from_secs(1)).expect("an instant in the past");
    gate.gate.state.lock().0 = Some(stale);
    check(&gate).await.unwrap();
    assert_eq!(peer.asked.load(Ordering::SeqCst), 2);
    peer.reconnect();
    check(&gate).await.unwrap();
    assert_eq!(peer.asked.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_server_that_is_not_connected_is_named_and_forgets_the_earlier_answer() {
    let peer = Arc::new(ScriptedPeer::supporting("node2:9000"));
    let gate = gate_over(vec![peer.clone()]);
    check(&gate).await.unwrap();
    *peer.connection.lock() = (String::new(), false);
    let error = check(&gate).await.unwrap_err();
    let unreachable = s3lite_errkit::find::<_, NativeRestoreUnreachableError>(&error).expect("unreachable");
    assert_eq!(unreachable.server, "node2:9000");
    assert!(gate.gate.state.lock().0.is_none());
}

#[tokio::test]
async fn a_server_that_does_not_know_the_question_blocks_and_is_asked_again_next_time() {
    let old = Arc::new(ScriptedPeer::answering("old", None));
    let other = Arc::new(ScriptedPeer::answering("other", Some("1")));
    for peer in [old, other] {
        let gate = gate_over(vec![peer.clone()]);
        let error = check(&gate).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &NativeRestoreError::NativeRestoreUnsupported), "{error:#}");
        let _ = check(&gate).await;
        assert_eq!(peer.asked.load(Ordering::SeqCst), 2, "a negative answer is not kept");
    }
}

#[tokio::test]
async fn an_answer_for_a_connection_that_changed_meanwhile_does_not_count() {
    let mut peer = ScriptedPeer::supporting("a");
    peer.on_ask = Some(Box::new(ScriptedPeer::reconnect));
    let gate = gate_over(vec![Arc::new(peer)]);
    let error = check(&gate).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &NativeRestoreError::NativeRestoreUnsupported), "{error:#}");
}

#[tokio::test]
async fn a_check_that_waits_for_another_one_past_its_deadline_gives_up() {
    let gate = gate_over(vec![Arc::new(ScriptedPeer::supporting("a"))]);
    let _other_check = gate.gate.turn.acquire().await.unwrap();
    let error = check(&gate).await.unwrap_err();
    assert!(error.to_string().contains("native restore is unavailable: context deadline exceeded"), "{error:#}");
}

#[tokio::test]
async fn a_server_that_never_answers_ends_the_check_at_the_deadline() {
    let peer = ScriptedPeer::supporting("a");
    peer.hangs.store(true, Ordering::SeqCst);
    let gate = gate_over(vec![Arc::new(peer)]);
    let error = check(&gate).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"), "{error:#}");
}

#[tokio::test]
async fn a_caller_that_gives_up_while_the_connections_are_read_ends_the_check() {
    let caller = Ctx::background().child();
    let mut peer = ScriptedPeer::supporting("a");
    let cancel = caller.clone();
    peer.on_connection_read = Some(Box::new(move || cancel.cancel()));
    let gate = gate_over(vec![Arc::new(peer)]);
    let error = gate.check(&caller).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"), "{error:#}");
}

#[tokio::test]
async fn a_caller_that_gives_up_while_the_servers_are_asked_ends_the_check() {
    let caller = Ctx::background().child();
    let mut peer = ScriptedPeer::supporting("a");
    let cancel = caller.clone();
    peer.on_ask = Some(Box::new(move |_| cancel.cancel()));
    let gate = gate_over(vec![Arc::new(peer)]);
    let error = gate.check(&caller).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"), "{error:#}");
}

fn leaked_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn client_of(state: &'static AppState, connection: Option<Arc<grid::Connection>>) -> Arc<PeerRESTClient> {
    let host = rpc_host_of(state);
    let url = url::Url::parse("http://127.0.0.1:9/peer-test").unwrap();
    Arc::new(PeerRESTClient {
        host: s3lite_kernel::domain::kernel::net::must_parse_host("127.0.0.1:9"),
        rest_client: Arc::new(s3lite_http::internal::rest::new_client(&url, s3lite_rpc_client::env::internode_transport(&*host), None)),
        grid_host: "http://127.0.0.1:9".to_string(),
        grid_conn: Box::new(move || connection.clone()),
    })
}

/// A grid of two nodes; the second one answers the restore capability question when `answering`.
async fn grid_with_peer(answering: bool) -> (TestGrid, Arc<grid::Connection>) {
    let grid = setup_test_grid(2).await.expect("grid");
    if answering {
        RESTORE_CAPABILITY_RPC.register_handler(&grid.managers[1], Arc::new(|params: &mut grid::MSS| restore_capability_handler(params)), &[]).expect("handler");
    }
    let connection = grid.managers[0].connection(&grid.hosts[1]).expect("connection");
    connection.wait_for_connect(Ctx::background()).await.expect("connected");
    (grid, connection)
}

#[tokio::test]
async fn a_peer_without_a_grid_connection_is_not_connected_and_cannot_be_asked() {
    let peer = RestorePeerClient { peer_rest_client: client_of(leaked_state(), None) };
    assert_eq!(peer.restore_server(), "127.0.0.1:9");
    assert_eq!(peer.restore_connection(), (String::new(), false));
    let error = peer.restore_capability(&Ctx::background()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerOfflineError::PeerOffline), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connected_peer_answers_with_its_version_and_names_its_connection() {
    let (grid, connection) = grid_with_peer(true).await;
    let peer = RestorePeerClient { peer_rest_client: client_of(leaked_state(), Some(connection)) };
    let (key, connected) = peer.restore_connection();
    assert!(connected && key.contains('/'), "{key}");
    assert_eq!(peer.restore_capability(&Ctx::background()).await.unwrap(), NATIVE_RESTORE_CAPABILITY);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_does_not_know_the_question_returns_an_error() {
    let (grid, connection) = grid_with_peer(false).await;
    let peer = RestorePeerClient { peer_rest_client: client_of(leaked_state(), Some(connection)) };
    assert!(peer.restore_capability(&Ctx::background()).await.is_err());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_whose_connection_dropped_is_not_connected() {
    let (grid, connection) = grid_with_peer(true).await;
    let peer = RestorePeerClient { peer_rest_client: client_of(leaked_state(), Some(connection.clone())) };
    grid.cleanup();
    for _ in 0..100 {
        if connection.stats().connected == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(peer.restore_connection(), (String::new(), false));
}

// DEBT(DOS-105, stage 2): builds a NotificationSys with peers, which lives in s3lite-notify-svc; port to the services test bed
#[cfg(any())]
#[tokio::test(flavor = "multi_thread")]
async fn the_servers_of_the_notification_system_are_the_peers_of_the_gate() {
    let (grid, connection) = grid_with_peer(true).await;
    let state = leaked_state();
    let client = client_of(state, Some(connection));
    *state.notify.notification_sys.write() = Some(Arc::new(NotificationSys { peer_clients: vec![client], all_peer_clients: Vec::new(), app: state }));
    assert_eq!(notification_restore_peers(&state.notify).len(), 1);
    native_restore_available(&state.ilm, &state.notify, &Ctx::background()).await.expect("the peer supports it");
    grid.cleanup();
}
