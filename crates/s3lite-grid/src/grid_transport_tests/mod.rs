//! Rust grid server and client in one process, over real TCP and the real websocket upgrade (internal/grid).
//!
//! Ports the shape of go-src/internal/grid/grid_test.go and connection_test.go: single requests, streams, errors,
//! mux ids, ping, disconnect and reconnect. `SetupTestGrid` starts one HTTP server per manager (hyper) and the
//! managers dial each other through `ConnectWS`, so every byte goes through the websocket handshake and framing code
//! that a Go peer would talk to. The last tests drive a manager with a hand written websocket client (frames built
//! from the Go sources, see grid_wire.rs) instead of a second Rust manager.

pub(crate) mod single_stream;
pub(crate) mod ping_connect;
pub(crate) mod assert_connect;
pub(crate) mod disconnect_fixture;
pub(crate) mod peer_fixture;

