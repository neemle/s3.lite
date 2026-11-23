//! Websocket opening handshake (RFC 6455 section 4) as github.com/gobwas/ws does it for the grid:
//! `ws.Dialer.Dial` on the client and `ws.UpgradeHTTP` / `HTTPUpgrader.Upgrade` on the server.
//!
//! This is the transport shim ("vendor websocket"): no websocket crate is used, the frame layer lives in
//! `connection::ws` / `part_02_wsutil::wsutil` (ported from gobwas/ws) and only the HTTP/1.1
//! upgrade exchange is implemented here on top of `sha1` and `base64`, which were already dependencies.
//!
//! Client request (gobwas `writeHandshakeRequest`, header order as gobwas writes it):
//! ```text
//! GET /minio/grid/v1 HTTP/1.1
//! Host: node1:9000
//! Upgrade: websocket
//! Connection: Upgrade
//! Sec-WebSocket-Key: <base64 of 16 random bytes>
//! Sec-WebSocket-Version: 13
//! Authorization: Bearer <jwt>
//! X-Minio-Time: <unix nanoseconds>
//! ```
//! Server reply: `101 Switching Protocols` with `Upgrade: websocket`, `Connection: Upgrade` and
//! `Sec-WebSocket-Accept: base64(sha1(key + GUID))`. Error replies are the ones gobwas picks (405, 400, 426).

#![warn(unused_must_use)]

mod constants;
mod ws_response;
mod ws_target;
mod ws_response_head;
mod ws_handshake_error;
mod prefixed_conn;

pub(crate) use constants::WS_GUID;
pub use constants::WS_NONCE_SIZE;
pub use ws_response::{
    ws_accept_key, ws_check_response, ws_client_request, ws_new_key, ws_parse_response_head,
    ws_parse_url, ws_server_handshake, ws_server_response_headers,
};
pub(crate) use ws_response::{ws_client_handshake, ws_header_has_token};
pub use ws_target::WsTarget;
pub use ws_response_head::WsResponseHead;
pub use ws_handshake_error::WsHandshakeError;
pub use prefixed_conn::PrefixedConn;

use constants::{WS_MAX_HEAD_SIZE};
