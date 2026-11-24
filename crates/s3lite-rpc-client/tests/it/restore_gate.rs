//! The gate of the native restore: a positive answer is kept while the connections stay the same, and the check fails when a
//! server is gone, reconnects or is older, or when the caller gives up.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::{NATIVE_RESTORE_CAPABILITY, NativeRestoreError, NativeRestoreUnreachableError, RESTORE_CAPABILITY_TTL, RestoreCapabilityGate, RestoreCapabilityPeer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// A server of the cluster that answers as its fields say; asking it may change its connection or the caller.
#[derive(Default)]
struct Scripted {
    gone: AtomicBool,
    connection: AtomicUsize,
    answer: &'static str,
    goes_away_when_asked: bool,
    reconnects_when_asked: bool,
    // the caller gives up when the connection is read / when the question arrives
    ends_on_connection: Option<Ctx>,
    ends_when_asked: Option<Ctx>,
}

impl Scripted {
    fn answering(answer: &'static str) -> Scripted {
        Scripted { answer, ..Default::default() }
    }

    fn native() -> Scripted {
        Scripted::answering(NATIVE_RESTORE_CAPABILITY)
    }
}

#[async_trait]
impl RestoreCapabilityPeer for Scripted {
    fn restore_server(&self) -> String {
        "node-2".to_string()
    }

    fn restore_connection(&self) -> (String, bool) {
        self.ends_on_connection.iter().for_each(Ctx::cancel);
        (format!("connection-{}", self.connection.load(Ordering::SeqCst)), !self.gone.load(Ordering::SeqCst))
    }

    async fn restore_capability(&self, _ctx: &Ctx) -> anyhow::Result<String> {
        self.ends_when_asked.iter().for_each(Ctx::cancel);
        self.gone.store(self.goes_away_when_asked, Ordering::SeqCst);
        self.connection.fetch_add(usize::from(self.reconnects_when_asked), Ordering::SeqCst);
        Ok(self.answer.to_string())
    }
}

fn gate() -> RestoreCapabilityGate {
    RestoreCapabilityGate { turn: tokio::sync::Semaphore::new(1), state: parking_lot::Mutex::new((None, Vec::new())) }
}

async fn check(peer: Scripted, ctx: &Ctx) -> anyhow::Result<()> {
    gate().check(vec![Arc::new(peer) as Arc<dyn RestoreCapabilityPeer>], ctx).await
}

#[tokio::test]
async fn a_server_that_goes_away_while_it_is_asked_fails_the_check_and_names_itself() {
    let error = check(Scripted { goes_away_when_asked: true, ..Scripted::native() }, &Ctx::background()).await.unwrap_err();
    assert!(error.to_string().contains("server node-2 is not reachable"), "{error}");
    // the same server is missing from the start
    let error = check(Scripted { gone: AtomicBool::new(true), ..Scripted::native() }, &Ctx::background()).await.unwrap_err();
    assert!(error.to_string().contains("server node-2 is not reachable"), "{error}");
    assert!(NativeRestoreUnreachableError::default().to_string().contains("a server of the cluster is not reachable"));
}

#[tokio::test]
async fn an_answer_of_the_native_protocol_is_kept_for_a_while_and_for_the_same_connections() {
    let gate = gate();
    let peers = vec![Arc::new(Scripted::native()) as Arc<dyn RestoreCapabilityPeer>];
    gate.check(peers.clone(), &Ctx::background()).await.unwrap();
    assert!(gate.answer_is_fresh(&["connection-0".to_string()]));
    assert!(!gate.answer_is_fresh(&["connection-1".to_string()]));
    // the second check is answered from the first
    gate.check(peers.clone(), &Ctx::background()).await.unwrap();
    // an answer that is too old is asked again
    gate.state.lock().0 = Some(std::time::Instant::now() - RESTORE_CAPABILITY_TTL - std::time::Duration::from_secs(1));
    assert!(!gate.answer_is_fresh(&["connection-0".to_string()]));
    gate.check(peers, &Ctx::background()).await.unwrap();
}

#[tokio::test]
async fn an_older_server_or_one_that_reconnects_while_it_is_asked_is_refused() {
    for peer in [Scripted::answering("1"), Scripted { reconnects_when_asked: true, ..Scripted::native() }] {
        let error = check(peer, &Ctx::background()).await.unwrap_err();
        assert_eq!(error.downcast_ref::<NativeRestoreError>(), Some(&NativeRestoreError::NativeRestoreUnsupported));
    }
}

// The caller gives up while the check waits for its turn, after the connections are read, or after the servers are asked.
#[tokio::test]
async fn a_check_whose_caller_has_ended_is_refused_wherever_it_is() {
    let refused = |error: anyhow::Error| assert!(error.to_string().contains("context deadline exceeded"), "{error}");

    let ended = Ctx::background().child();
    ended.cancel();
    let waiting = gate();
    let held = waiting.turn.acquire().await.unwrap();
    refused(waiting.check(vec![Arc::new(Scripted::native()) as Arc<dyn RestoreCapabilityPeer>], &ended).await.unwrap_err());
    drop(held);

    let caller = Ctx::background().child();
    refused(check(Scripted { ends_on_connection: Some(caller.clone()), ..Scripted::native() }, &caller).await.unwrap_err());
    let caller = Ctx::background().child();
    refused(check(Scripted { ends_when_asked: Some(caller.clone()), ..Scripted::native() }, &caller).await.unwrap_err());
}
