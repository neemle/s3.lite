//! A stream or a round trip that meets a reconnect at an unlucky moment: what finished stays finished, what was cut short
//! says so once.
use super::{new_mux_client, ChanTx, MuxClient, Response};
use crate::internal::grid::msg::{Message, FLAG_PAYLOAD_IS_ERR, OP_MUX_SERVER_MSG, OP_REQUEST};
use crate::internal::grid::HANDLER_TEST;
use crate::transport_tests::support::server_side;
use s3lite_ctx::Ctx;
use std::hint::spin_loop;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

// The reply is queued before the client is closed: a new connection that comes in between takes nothing from the caller.
#[tokio::test]
async fn a_round_trip_that_has_its_reply_is_not_cut_off() {
    let (_manager, connection) = server_side();
    for _ in 0..200 {
        let client = connection.new_mux_client(Ctx::background()).unwrap();
        let (tx, mut rx) = mpsc::channel::<Response>(1);
        let request = Message { op: OP_REQUEST, handler: HANDLER_TEST, ..Default::default() };
        client.register_and_send(ChanTx::new(tx), request).unwrap();
        client.response(client.recv_seq.load(Ordering::SeqCst), Response { msg: Some(vec![1]), err: None });
        client.cut_off();
        let reply = client.wait_for_response(&client.ctx, &mut rx).await;
        assert_eq!(reply.expect("the reply that arrived"), vec![1]);
    }
}

/// Runs `first` here and a new connection's `cut_off` on another thread, at many different distances from each other.
/// Gives `holds` what `first` returned together with what its requester was told, and returns the rounds where it did not.
fn race_with_cut_off<T>(rounds: usize, prepare: impl Fn(&MuxClient), first: impl Fn(&MuxClient, &ChanTx<Response>) -> T, holds: impl Fn(T, Option<Response>) -> bool) -> Vec<usize> {
    let (_manager, connection) = server_side();
    let slot: Mutex<Option<Arc<MuxClient>>> = Mutex::new(None);
    let (turn, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let wait_for = |counter: &AtomicUsize, round: usize| {
        let mut spins = 0u32;
        while counter.load(Ordering::Acquire) < round {
            spins = spins.wrapping_add(1);
            if spins % 4096 == 0 { std::thread::yield_now() } else { spin_loop() }
        }
    };
    let mut failed = Vec::new();
    let runtime = tokio::runtime::Handle::current();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _guard = runtime.enter();
            for round in 1..=rounds {
                wait_for(&turn, round);
                let client = slot.lock().unwrap().clone().unwrap();
                client.cut_off();
                done.store(round, Ordering::Release);
            }
        });
        for round in 1..=rounds {
            let client = new_mux_client(Ctx::background(), round as u64, connection.clone());
            prepare(&client);
            let (tx, mut rx) = mpsc::channel::<Response>(1);
            let handler = ChanTx::new(tx);
            *slot.lock().unwrap() = Some(client.clone());
            turn.store(round, Ordering::Release);
            (0..round % 256).for_each(|_| spin_loop());
            let outcome = first(&client, &handler);
            wait_for(&done, round);
            if !holds(outcome, rx.try_recv().ok()) {
                failed.push(round);
            }
            while connection.out_queue_rx.try_lock().expect("nobody else reads the queue").try_recv().is_ok() {}
        }
    });
    failed
}

// The ping check gives up on the stream while a new connection cuts it off: the loop ends, so the reason must be there.
#[tokio::test]
async fn a_stream_the_ping_check_ends_is_told_why_even_when_it_is_cut_off_meanwhile() {
    let silent = race_with_cut_off(
        30_000,
        |client| client.last_pong.store(0, Ordering::SeqCst),
        |client, handler| client.do_ping(handler),
        |goes_on, told| goes_on || told.is_some_and(|response| response.err.is_some()),
    );
    assert!(silent.is_empty(), "the loop ends and nothing says why, in rounds {silent:?}");
}

// The caller cancels while a new connection cuts the stream off: the loop ends, so a reason must be there.
#[tokio::test]
async fn a_stream_the_caller_cancels_is_told_so_even_when_it_is_cut_off_meanwhile() {
    let silent = race_with_cut_off(
        600_000,
        |client| client.cancel_fn.cancel(),
        |client, handler| client.on_stream_cancelled(handler),
        |(), told| told.is_some_and(|response| response.err.is_some()),
    );
    assert!(silent.is_empty(), "the loop ends and nothing says why, in rounds {silent:?}");
}

// A reader of `Stream::responses` gets the error of the server once.
#[tokio::test]
async fn the_error_of_the_server_reaches_a_reader_of_the_responses_once() {
    let (_manager, connection) = server_side();
    for round in 0..200 {
        let client = connection.new_mux_client(Ctx::background()).unwrap();
        let mux_id = client.mux_id.load(Ordering::SeqCst);
        let mut stream = client.request_stream(HANDLER_TEST, b"go", 4).await.unwrap();
        let seq = client.recv_seq.load(Ordering::SeqCst);
        let failure = Message { op: OP_MUX_SERVER_MSG, mux_id, seq, flags: FLAG_PAYLOAD_IS_ERR, payload: Some(b"boom".to_vec()), ..Default::default() };
        connection.handle_mux_server_msg(&Ctx::background(), failure).await;
        let mut errors = 0;
        while let Some(response) = stream.responses.recv().await {
            errors += usize::from(response.err.is_some());
        }
        assert_eq!(errors, 1, "round {round}");
        while connection.out_queue_rx.lock().await.try_recv().is_ok() {}
    }
}
