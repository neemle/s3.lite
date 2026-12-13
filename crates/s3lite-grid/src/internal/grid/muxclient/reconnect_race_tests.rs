//! A stream or a round trip that meets a reconnect at an unlucky moment: what finished stays finished, what was cut short
//! says so once.
use super::{new_mux_client, ChanTx, MuxClient, Response};
use crate::internal::grid::connection::Connection;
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
        let reply = client.wait_for_response(&client.caller, &mut rx).await;
        assert_eq!(reply.expect("the reply that arrived"), vec![1]);
    }
}

/// One side of a race with the `cut_off` of a new connection.
struct Race<T> {
    rounds: usize,
    prepare: fn(&MuxClient),
    first: fn(&MuxClient, &ChanTx<Response>) -> T,
    /// Judges what `first` returned together with what its requester was told.
    holds: fn(T, Option<Response>) -> bool,
}

/// The hand-over between the thread that runs `first` and the one that cuts off.
#[derive(Default)]
struct Turns {
    client: Mutex<Option<Arc<MuxClient>>>,
    turn: AtomicUsize,
    done: AtomicUsize,
}

fn wait_for(counter: &AtomicUsize, round: usize) {
    let mut spins = 0u32;
    while counter.load(Ordering::Acquire) < round {
        spins = spins.wrapping_add(1);
        if spins % 4096 == 0 { std::thread::yield_now() } else { spin_loop() }
    }
}

fn cut_off_in_turn(turns: &Turns, rounds: usize) {
    for round in 1..=rounds {
        wait_for(&turns.turn, round);
        let client = turns.client.lock().unwrap().clone().expect("the client of the round");
        client.cut_off();
        turns.done.store(round, Ordering::Release);
    }
}

impl<T> Race<T> {
    /// Runs the rounds, at many different distances between the two sides; returns the rounds where `holds` did not.
    fn lost_rounds(&self) -> Vec<usize> {
        let (_manager, connection) = server_side();
        let turns = Turns::default();
        std::thread::scope(|scope| {
            scope.spawn(|| cut_off_in_turn(&turns, self.rounds));
            (1..=self.rounds).filter(|round| !self.round_holds(&connection, &turns, *round)).collect()
        })
    }

    fn round_holds(&self, connection: &Arc<Connection>, turns: &Turns, round: usize) -> bool {
        let client = new_mux_client(Ctx::background(), round as u64, connection.clone());
        (self.prepare)(&client);
        let (tx, mut rx) = mpsc::channel::<Response>(1);
        let handler = ChanTx::new(tx);
        *turns.client.lock().unwrap() = Some(client.clone());
        turns.turn.store(round, Ordering::Release);
        (0..round % 256).for_each(|_| spin_loop());
        let outcome = (self.first)(&client, &handler);
        wait_for(&turns.done, round);
        while connection.out_queue_rx.try_lock().expect("nobody else reads the queue").try_recv().is_ok() {}
        (self.holds)(outcome, rx.try_recv().ok())
    }
}

// The ping check gives up on the stream while a new connection cuts it off: the loop ends, so the reason must be there.
#[tokio::test]
async fn a_stream_the_ping_check_ends_is_told_why_even_when_it_is_cut_off_meanwhile() {
    let race = Race {
        rounds: 30_000,
        prepare: |client| client.last_pong.store(0, Ordering::SeqCst),
        first: |client, handler| client.do_ping(handler),
        holds: |goes_on, told| goes_on || told.is_some_and(|response| response.err.is_some()),
    };
    let silent = race.lost_rounds();
    assert!(silent.is_empty(), "the loop ends and nothing says why, in rounds {silent:?}");
}

// The caller cancels while a new connection cuts the stream off: the loop ends, so a reason must be there.
#[tokio::test]
async fn a_stream_the_caller_cancels_is_told_so_even_when_it_is_cut_off_meanwhile() {
    let race = Race {
        rounds: 600_000,
        prepare: |client| client.cancel_fn.cancel(),
        first: |client, handler| client.on_stream_cancelled(handler),
        holds: |(), told| told.is_some_and(|response| response.err.is_some()),
    };
    let silent = race.lost_rounds();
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
