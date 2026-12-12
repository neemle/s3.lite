//! Which outcome a round trip has when several arrive together: the caller's own deadline or cancel first, else a reply
//! that was delivered, else what ended the call.
use super::{new_mux_client, MuxClient, Response};
use crate::internal::grid::connection::Connection;
use crate::internal::grid::HANDLER_TEST;
use crate::transport_tests::support::server_side;
use futures::task::noop_waker_ref;
use s3lite_ctx::Ctx;
use std::future::Future;
use std::hint::spin_loop;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

/// A round trip that brings its own deadline, so that no timer is made for it.
fn client_of(connection: &Arc<Connection>, caller: Ctx, mux_id: usize) -> Arc<MuxClient> {
    let client = new_mux_client(caller, mux_id as u64, connection.clone());
    *client.deadline.lock() = Duration::from_secs(60);
    client
}

fn reply() -> Response {
    Response { msg: Some(vec![1]), err: None }
}

#[tokio::test]
async fn a_reply_that_arrives_after_the_caller_gave_up_is_not_a_success() {
    let (_manager, connection) = server_side();
    let caller = Ctx::background().child();
    let client = client_of(&connection, caller.clone(), 1);
    let mut call = Box::pin(client.roundtrip(HANDLER_TEST, vec![]));
    let mut context = Context::from_waker(noop_waker_ref());
    assert!(call.as_mut().poll(&mut context).is_pending());
    caller.cancel();
    client.response(0, reply());
    assert_eq!(call.await.expect_err("the caller has given up").to_string(), "context canceled");
}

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

/// The other side: the reply is queued, then a new connection cuts the client off.
fn reply_and_cut_off_in_turn(turns: &Turns, rounds: usize) {
    for round in 1..=rounds {
        wait_for(&turns.turn, round);
        let client = turns.client.lock().unwrap().clone().expect("the client of the round");
        (0..round % 256).for_each(|_| spin_loop());
        client.response(0, reply());
        client.cut_off();
        turns.done.store(round, Ordering::Release);
    }
}

/// Polls the round trip without a pause while the other side works; true when the reply came out of it.
fn answered(connection: &Arc<Connection>, turns: &Turns, round: usize) -> bool {
    let client = client_of(connection, Ctx::background(), round);
    let mut call = Box::pin(tokio::task::unconstrained(client.roundtrip(HANDLER_TEST, vec![])));
    let mut context = Context::from_waker(noop_waker_ref());
    assert!(call.as_mut().poll(&mut context).is_pending());
    *turns.client.lock().unwrap() = Some(client.clone());
    turns.turn.store(round, Ordering::Release);
    let outcome = loop {
        if let Poll::Ready(outcome) = call.as_mut().poll(&mut context) {
            break outcome;
        }
    };
    wait_for(&turns.done, round);
    while connection.out_queue_rx.try_lock().expect("nobody else reads the queue").try_recv().is_ok() {}
    outcome.is_ok()
}

#[tokio::test]
async fn a_reply_queued_before_a_new_connection_is_returned_whenever_the_two_arrive() {
    const ROUNDS: usize = 200_000;
    let (_manager, connection) = server_side();
    let turns = Turns::default();
    let lost: Vec<usize> = std::thread::scope(|scope| {
        scope.spawn(|| reply_and_cut_off_in_turn(&turns, ROUNDS));
        (1..=ROUNDS).filter(|round| !answered(&connection, &turns, *round)).collect()
    });
    assert!(lost.is_empty(), "the reply was lost in rounds {lost:?}");
}
