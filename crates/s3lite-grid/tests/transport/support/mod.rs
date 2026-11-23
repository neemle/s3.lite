//! Hand-written websocket peers for the transport tests.

mod constants;
mod read_frame;
mod server_under_test;
mod connect_as;
mod wire;
mod raw_peer;
mod fake_server;
mod fake_connection;

pub use constants::TIMEOUT;
pub use read_frame::{
    client_frame, eventually, eventually_within, install_crypto_provider, options, peer_name,
    read_head, read_raw_frame, server_frame, should_connect, upgrade_request,
};
pub use server_under_test::ServerUnderTest;
pub use connect_as::ConnectAs;
pub use wire::Wire;
pub use raw_peer::RawPeer;
pub use fake_server::FakeServer;
pub use fake_connection::FakeConnection;

use read_frame::{unpack};
