//! Rust grid server and client in one process, over real TCP and the real websocket upgrade (internal/grid).
//!
//! Ports the shape of go-src/internal/grid/grid_test.go and connection_test.go: single requests, streams, errors,
//! mux ids, ping, disconnect and reconnect. `SetupTestGrid` starts one HTTP server per manager (hyper) and the
//! managers dial each other through `ConnectWS`, so every byte goes through the websocket handshake and framing code
//! that a Go peer would talk to. The last tests drive a manager with a hand written websocket client (frames built
//! from the Go sources, see grid_wire.rs) instead of a second Rust manager.

mod single_stream;
mod ping_connect;
mod assert_connect;
mod disconnect_fixture;
mod peer_fixture;

use single_stream::{blocking_single_handler, echo, signalling_stream_handler};
use ping_connect::{assert_connect_accepted, assert_upgrade_head, decode_connect_response, peer_manager, send_frame, should_connect, websocket_handshake};
use disconnect_fixture::{DisconnectFixture};
use peer_fixture::{PeerFixture};
