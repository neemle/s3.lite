//! `peerRESTClient` over REST: request shape, auth, the not-reachable mapping and the closed / offline states.
use s3lite_admin_types as admin;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use crate::cmd::*;
use s3lite_rpc_proto::cmd::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) struct ScriptedHost(pub(super) Arc<dyn s3lite_http::internal::http::RoundTripper>);

impl crate::RpcClientHost for ScriptedHost {
    fn internode_transport(&self) -> Option<Arc<dyn s3lite_http::internal::http::RoundTripper>> {
        Some(self.0.clone())
    }
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

pub(super) struct InMemoryRequest {
    pub(super) first_line: String,
    pub(super) body: Vec<u8>,
}

pub(super) fn in_memory_http_peer(
    reply_status: u16,
    reply_body: Vec<u8>,
) -> (Arc<dyn crate::RpcClientHost>, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (request_tx, request_rx) = tokio::sync::oneshot::channel();
    let request_tx = Arc::new(Mutex::new(Some(request_tx)));
    let mut transport = s3lite_http::internal::http::Transport::default();
    transport.tls_client_config = Some(Box::new(s3lite_http::internal::http::TlsConfig {
        root_c_as: Some(s3lite_http::pkg::certs::new_cert_pool().to_root_cert_store()),
        ..Default::default()
    }));
    transport.dial_context = Some(Arc::new(move |_ctx, _network, _address| {
        let request_tx = request_tx.clone();
        let reply_body = reply_body.clone();
        Box::pin(async move {
            let (client, mut peer) = tokio::io::duplex(4096);
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                let headers_end = loop {
                    if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                        break end + 4;
                    }
                    let count = peer.read(&mut chunk).await.unwrap();
                    assert_ne!(count, 0, "request ended before its headers");
                    request.extend_from_slice(&chunk[..count]);
                };
                let headers = std::str::from_utf8(&request[..headers_end]).unwrap();
                let first_line = headers.lines().next().unwrap().to_string();
                let body_len = headers.lines().filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, value)| value.trim().parse::<usize>().unwrap());
                let request_end = headers_end + body_len;
                while request.len() < request_end {
                    let count = peer.read(&mut chunk).await.unwrap();
                    assert_ne!(count, 0, "request ended before its body");
                    request.extend_from_slice(&chunk[..count]);
                }
                if let Some(tx) = request_tx.lock().unwrap().take() {
                    let _ = tx.send(InMemoryRequest { first_line, body: request[headers_end..request_end].to_vec() });
                }
                let reason = if reply_status == 200 { "OK" } else { "Service Unavailable" };
                let response = format!(
                    "HTTP/1.1 {reply_status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply_body.len()
                );
                peer.write_all(response.as_bytes()).await.unwrap();
                peer.write_all(&reply_body).await.unwrap();
                peer.shutdown().await.unwrap();
            });
            Ok(Box::new(client) as s3lite_http::internal::http::Conn)
        })
    }));
    (Arc::new(ScriptedHost(Arc::new(transport))), request_rx)
}

fn memory_peer_with_reply(
    status: u16,
    bytes: Vec<u8>,
) -> (PeerRESTClient, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    let (host, request) = in_memory_http_peer(status, bytes);
    let address = s3lite_kernel::domain::kernel::net::must_parse_host("peer.test:9000");
    (new_peer_rest_client(&address, "", host), request)
}

fn gob_body<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut bytes = Vec::new();
    crate::gob::new_encoder(&mut bytes).encode_value(value).unwrap();
    bytes
}

fn peer_waiting_for_grid() -> (PeerRESTClient, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    let (host, request) = in_memory_http_peer(200, Vec::new());
    let address = s3lite_kernel::domain::kernel::net::must_parse_host("peer.test:9000");
    (new_peer_rest_client(&address, "http://peer.test:9000", host), request)
}

fn assert_grid_disconnected<T>(result: anyhow::Result<T>) {
    let error = result.err().expect("this operation requires a grid connection");
    assert_eq!(grid::is_remote_err(&error), Some((*grid::ERR_DISCONNECTED).clone()));
}

mod peer_reported_tests;
mod peer_backlog_tests;
