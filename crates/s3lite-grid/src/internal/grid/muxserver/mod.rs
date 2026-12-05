//! PORT OF go-src/internal/grid/muxserver.go (392 lines)

#![warn(unused_must_use)]

mod mux_server;
mod stream_spawn;
mod ack_gate;

pub use mux_server::MuxServer;
pub(crate) use stream_spawn::new_mux_stream;


#[cfg(test)]
mod closed_mux_tests;
#[cfg(test)]
mod alive_check_tests;
