//! A real manager that dials a raw websocket server: what the client does with a server that refuses, lies, goes away
//! or answers out of order.

mod answer_assert;
mod stream_server;

use answer_assert::{connected, open_stream, register_stream, streaming_pair};
