//! PORT OF go-src/internal/grid/muxclient.go (662 lines)

#![warn(unused_must_use)]

mod chan_tx;
mod muxclient_functions;
mod mux_client_resp;
mod mux_client;
mod mux_client_close_deliver;
mod response;
mod connection_impls;
mod stream_error;

pub(crate) use chan_tx::ChanTx;
pub(crate) use muxclient_functions::tick_opt;
pub use muxclient_functions::new_mux_client;
pub(crate) use mux_client_resp::MuxClientResp;
pub use mux_client::MuxClient;
pub use response::Response;
pub use stream_error::StreamError;

use muxclient_functions::{deliver_error_and_close};
