use super::*;

#[tokio::test]
async fn a_lost_connection_cancels_the_calls_in_both_directions() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    // a call this side made, and a stream the peer opened here
    let call = connection.new_mux_client(Ctx::background()).unwrap();
    let ctx = Ctx::background().child();
    let served = Arc::new(MuxServer {
        id: 5,
        last_ping: std::sync::atomic::AtomicI64::new(0),
        send_seq: parking_lot::Mutex::new(0),
        recv_seq: parking_lot::Mutex::new(0),
        resp: None,
        base_flags: Flags(0),
        cancel: ctx.clone(),
        ctx,
        parent: connection.clone(),
        send_mu: tokio::sync::Mutex::new(()),
        out_block: parking_lot::Mutex::new(None),
        client_ping_interval: Duration::from_secs(15),
    });
    connection.in_stream.insert(served.id, served.clone());
    assert_eq!((connection.outgoing.size(), connection.in_stream.size()), (1, 1));

    connection.disconnected();

    assert!(call.ctx.is_cancelled(), "the caller is told that the remote is disconnected");
    assert_eq!(call.ctx.cause_err().expect("a cause").to_string(), super::super::err_disconnected().to_string());
    assert!(served.ctx.is_cancelled(), "the handler of the peer's stream is cancelled");
    assert_eq!((connection.outgoing.size(), connection.in_stream.size()), (0, 0));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
