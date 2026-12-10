use super::NotificationSys;
use crate::internal::grid::{self, ws, wsutil};
use crate::pkg::net::parse_host;
use crate::{AppState, admin_types, rpc_host_of};
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::cmd::{PeerRESTClient, new_peer_rest_client};
use std::{sync::Arc, time::Duration};
use tokio::io::DuplexStream;
use xxhash_rust::xxh3::xxh3_64;

mod bucket_deletion;
mod cluster_inventory;
mod control_plane;
mod replication_reports;
mod storage_topology;
mod tier_and_bandwidth;

fn peer(app: &'static AppState, endpoint: &str, online: bool) -> Arc<PeerRESTClient> {
    let host = parse_host(endpoint.strip_prefix("http://").unwrap()).unwrap();
    let mut peer = new_peer_rest_client(&host, endpoint, rpc_host_of(app));
    Arc::get_mut(&mut peer.rest_client).unwrap().health_check_fn =
        Some(Arc::new(move || Box::pin(async move { online })));
    Arc::new(peer)
}

async fn read_message(stream: &mut DuplexStream) -> grid::Message {
    let (bytes, opcode) = wsutil::read_client_data(stream).await.unwrap();
    assert_eq!(opcode, ws::OP_BINARY);
    let mut message = grid::Message::default();
    let (_, remaining) = message.parse(&bytes).unwrap();
    assert!(remaining.is_empty());
    message
}

async fn write_message(stream: &mut DuplexStream, reply: grid::Message) {
    let bytes = reply.marshal_msg(Vec::new()).unwrap();
    wsutil::write_message(stream, ws::STATE_SERVER_SIDE, ws::OP_BINARY, bytes)
        .await
        .unwrap();
}

struct RpcReply {
    handler: grid::HandlerID,
    fields: &'static [(&'static str, &'static str)],
    payload: Vec<u8>,
}

fn acknowledgement(handler: grid::HandlerID, fields: &'static [(&'static str, &'static str)]) -> RpcReply {
    RpcReply {
        handler,
        fields,
        payload: Vec::new(),
    }
}

async fn answer_requests(mut stream: DuplexStream, replies: Vec<RpcReply>, ctx: Ctx) {
    let request = read_message(&mut stream).await;
    assert_eq!(request.op, grid::OP_CONNECT);
    let response = grid::ConnectResp {
        id: [1; 16],
        accepted: true,
        ..Default::default()
    };
    write_message(
        &mut stream,
        grid::Message {
            op: grid::OP_CONNECT_RESPONSE,
            payload: Some(response.marshal_msg(Vec::new()).unwrap()),
            ..Default::default()
        },
    )
    .await;

    for reply in replies {
        let request = read_message(&mut stream).await;
        assert_eq!(request.op, grid::OP_REQUEST);
        assert_eq!(request.handler, reply.handler);
        if !reply.fields.is_empty() {
            let mut arguments = grid::new_mss();
            arguments.unmarshal_msg(request.payload.as_deref().unwrap()).unwrap();
            for &(key, value) in reply.fields {
                assert_eq!(arguments.get_value(key), value, "{:?}: {key}", reply.handler);
            }
        }
        write_message(
            &mut stream,
            grid::Message {
                mux_id: request.mux_id,
                seq: request.seq,
                op: grid::OP_RESPONSE,
                flags: grid::FLAG_EOF,
                payload: Some(reply.payload),
                ..Default::default()
            },
        )
        .await;
    }
    ctx.cancelled().await;
}

fn grid_endpoints() -> (&'static str, &'static str) {
    let mut local = "http://node-a.invalid:9000";
    let mut remote = "http://node-b.invalid:9000";
    if (xxh3_64(format!("{local}{remote}").as_bytes()), local)
        > (xxh3_64(format!("{remote}{local}").as_bytes()), remote)
    {
        std::mem::swap(&mut local, &mut remote);
    }
    (local, remote)
}

async fn connected_peer(
    app: &'static AppState,
    ctx: &Ctx,
    replies: Vec<RpcReply>,
) -> (Arc<PeerRESTClient>, tokio::task::JoinHandle<()>) {
    let (local, remote) = grid_endpoints();
    let (client_io, peer_io) = tokio::io::duplex(64 * 1024);
    let transport = Arc::new(Mutex::new(Some(client_io)));
    let responder = tokio::spawn(answer_requests(peer_io, replies, ctx.clone()));
    let manager = grid::new_manager(
        ctx.clone(),
        grid::ManagerOptions {
            local: local.into(),
            hosts: vec![local.into(), remote.into()],
            dialer: Some(Arc::new(move |_, host| {
                assert_eq!(host, remote);
                let stream = transport.lock().take();
                Box::pin(async move {
                    Ok(Box::new(stream.ok_or_else(|| anyhow::anyhow!("duplex already used"))?) as grid::NetConn)
                })
            })),
            auth_fn: Some(Arc::new(|| "test".into())),
            auth_token: Some(Arc::new(|_| Ok(()))),
            single_request_timeout: Some(Duration::from_secs(2)),
            ..Default::default()
        },
    )
    .unwrap();
    let deadline = ctx.with_timeout(Duration::from_secs(2));
    manager
        .connection(remote)
        .unwrap()
        .wait_for_connect(deadline.clone())
        .await
        .unwrap();
    app.infra.grid.store(Some(manager));
    (peer(app, remote, true), responder)
}

mod error_connected_tests;
