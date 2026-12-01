use super::*;
use crate::cmd::{AppState, rpc_host_of};
use crate::pkg::net::parse_host;
use s3lite_rpc_client::cmd::new_peer_rest_client;

#[tokio::test]
async fn the_restore_gate_labels_each_peer_with_its_notification_address() {
    let app = Box::leak(Box::new(AppState::new()));
    let clients = ["east.example.test:9000", "west.example.test:9001"].map(|address| {
        let host = parse_host(address).unwrap();
        Arc::new(new_peer_rest_client(&host, address, rpc_host_of(app)))
    });
    let peers = restore_peers_from_clients(&clients);
    let servers: Vec<_> = peers.iter().map(|peer| peer.restore_server()).collect();
    assert_eq!(servers, ["east.example.test:9000", "west.example.test:9001"]);
}
