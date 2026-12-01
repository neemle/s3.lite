use super::HttpListener;
use crate::internal::http::listener::{AcceptResult, TCPOptions};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn failed_accept() -> AcceptResult {
    AcceptResult::of(Err(std::io::Error::other("accept failed")))
}

/// A listener with a hand-made accept channel of room for one result.
fn listener_with_channel() -> (HttpListener, mpsc::Sender<AcceptResult>) {
    let (sender, receiver) = mpsc::channel(1);
    let token = CancellationToken::new();
    let listener = HttpListener {
        opts: TCPOptions::default(),
        listeners: parking_lot::Mutex::new(Vec::new()),
        addrs: vec!["127.0.0.1:1".parse().unwrap()],
        accept_ch_tx: sender.clone(),
        accept_ch: tokio::sync::Mutex::new(receiver),
        ctx_done_ch: token.clone(),
        ctx_canceler: token,
    };
    (listener, sender)
}

#[test]
fn a_listener_with_several_addresses_uses_a_wildcard_and_preserves_its_address_list() {
    let (mut listener, _) = listener_with_channel();
    let extra = "[::1]:1".parse().unwrap();
    listener.addrs.push(extra);
    assert_eq!(listener.addrs(), ["127.0.0.1:1".parse().unwrap(), extra]);
    assert_eq!(listener.addr(), "0.0.0.0:1".parse().unwrap());
}

#[tokio::test]
async fn an_accept_error_of_a_listener_is_what_accept_conn_returns() {
    let (listener, sender) = listener_with_channel();
    sender.send(failed_accept()).await.unwrap();
    let error = listener.accept_conn().await.err().unwrap();
    assert_eq!(error.to_string(), "accept failed");
}

#[tokio::test]
async fn a_listener_that_was_closed_refuses_to_accept() {
    let (listener, _sender) = listener_with_channel();
    listener.close();
    assert_eq!(listener.accept_conn().await.err().unwrap().to_string(), "invalid argument");
}

#[tokio::test]
async fn an_accept_loop_that_is_stopped_while_it_waits_to_hand_over_a_connection_ends() {
    let tcp = Arc::new(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
    let address = tcp.local_addr().unwrap();
    let (sender, mut receiver) = mpsc::channel(1);
    sender.send(failed_accept()).await.unwrap(); // the channel is full: the next result cannot be handed over
    let _client = tokio::net::TcpStream::connect(address).await.unwrap();
    let token = CancellationToken::new();
    token.cancel(); // the connection is accepted first (the accept comes first in the select), then the loop is stopped
    HttpListener::accept_loop(tcp, sender, token).await;
    assert!(receiver.recv().await.unwrap().err.is_some());
}

#[tokio::test]
async fn a_connection_is_accepted_through_the_channel_and_the_loop_ends_when_it_is_stopped_while_waiting() {
    let tcp = Arc::new(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
    let address = tcp.local_addr().unwrap();
    let (listener, sender) = listener_with_channel();
    let token = CancellationToken::new();
    let accepting = tokio::spawn(HttpListener::accept_loop(tcp, sender, token.clone()));
    let _client = tokio::net::TcpStream::connect(address).await.unwrap();
    let accepted = listener.accept_conn().await.unwrap();
    assert_eq!(accepted.remote.unwrap().ip().to_string(), "127.0.0.1");
    token.cancel();
    accepting.await.unwrap();
}
