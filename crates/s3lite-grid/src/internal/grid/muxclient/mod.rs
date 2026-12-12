
#![warn(unused_must_use)]

mod chan_tx;
mod muxclient_functions;
mod mux_client_resp;
mod mux_client;
mod mux_client_close_deliver;
mod response;
mod round_trip;
mod connection_impls;
mod stream_error;

pub(crate) use chan_tx::ChanTx;
pub(crate) use muxclient_functions::tick_opt;
pub use muxclient_functions::new_mux_client;
pub(crate) use mux_client_resp::MuxClientResp;
pub use mux_client::MuxClient;
pub use response::Response;
pub use stream_error::StreamError;


#[cfg(test)]
mod blocked_response_tests;
#[cfg(test)]
mod reconnect_race_tests;
#[cfg(test)]
mod round_trip_outcome_tests;
#[cfg(test)]
mod stream_end_tests;
#[cfg(test)]
mod queue_and_loop_end_tests;
#[cfg(test)]
mod out_order_tests;
