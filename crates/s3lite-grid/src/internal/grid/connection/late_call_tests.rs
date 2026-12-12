//! A call that is registered while the connection gives up its calls is ended with them or stays known: never neither.
use super::Connection;
use crate::internal::grid::muxclient::MuxClient;
use crate::transport_tests::support::server_side;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const ROUNDS: usize = 200;

/// Enough calls that giving them up takes a while.
fn fill(connection: &Arc<Connection>) {
    for _ in 0..500 {
        connection.new_mux_client(Ctx::background()).unwrap();
    }
}

fn register_on_another_thread(connection: &Arc<Connection>) -> std::thread::JoinHandle<Vec<Arc<MuxClient>>> {
    let connection = connection.clone();
    std::thread::spawn(move || (0..50).map(|_| connection.new_mux_client(Ctx::background()).unwrap()).collect())
}

fn forgotten(connection: &Connection, late: &[Arc<MuxClient>]) -> usize {
    let known = |client: &Arc<MuxClient>| connection.outgoing.load(&client.mux_id.load(Ordering::SeqCst)).is_some();
    late.iter().filter(|client| !client.ctx.is_cancelled() && !known(client)).count()
}

#[tokio::test]
async fn a_call_registered_while_a_lost_connection_is_given_up_is_not_forgotten() {
    let (_manager, connection) = server_side();
    for round in 0..ROUNDS {
        fill(&connection);
        let registering = register_on_another_thread(&connection);
        connection.disconnected();
        let late = registering.join().unwrap();
        assert_eq!(forgotten(&connection, &late), 0, "round {round}");
        connection.disconnected();
    }
}

#[tokio::test]
async fn a_call_registered_while_a_new_connection_is_adopted_is_not_forgotten() {
    let (_manager, connection) = server_side();
    *connection.remote_id.lock() = Some(uuid::Uuid::from_bytes([1u8; 16]));
    for round in 0..ROUNDS {
        fill(&connection);
        let registering = register_on_another_thread(&connection);
        drop(connection.adopt_remote([2u8; 16]).await);
        let late = registering.join().unwrap();
        assert_eq!(forgotten(&connection, &late), 0, "round {round}");
        connection.disconnected();
    }
}
