//! The gate of native restore: every other server of the cluster must answer that it speaks the protocol, on the connection
//! it was asked on, before a restore may start.
use super::*;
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

fn gate_over(peers: Vec<Arc<ScriptedPeer>>) -> RestoreCapabilityGate {
    let listed: Vec<Arc<dyn RestoreCapabilityPeer>> = peers.into_iter().map(|peer| peer as Arc<dyn RestoreCapabilityPeer>).collect();
    RestoreCapabilityGate {
        peers: Box::new(move |_| listed.clone()),
        turn: tokio::sync::Semaphore::new(1),
        state: parking_lot::Mutex::new((None, Vec::new())),
    }
}

async fn check(gate: &RestoreCapabilityGate) -> Result<()> {
    gate.check(&AppState::new().notify, &Ctx::background()).await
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
    gate.state.lock().0 = Some(stale);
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
    assert!(gate.state.lock().0.is_none());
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
    let _other_check = gate.turn.acquire().await.unwrap();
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
    let error = gate.check(&AppState::new().notify, &caller).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"), "{error:#}");
}

#[tokio::test]
async fn a_caller_that_gives_up_while_the_servers_are_asked_ends_the_check() {
    let caller = Ctx::background().child();
    let mut peer = ScriptedPeer::supporting("a");
    let cancel = caller.clone();
    peer.on_ask = Some(Box::new(move |_| cancel.cancel()));
    let gate = gate_over(vec![Arc::new(peer)]);
    let error = gate.check(&AppState::new().notify, &caller).await.unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"), "{error:#}");
}
