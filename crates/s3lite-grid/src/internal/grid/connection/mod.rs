
#![warn(unused_must_use)]

mod grid_err;
mod grid_log;
mod encode_frame;
mod map_of;
mod wait_group;
mod conn_handle;
mod conn_writer_ref;
pub mod ws;
pub mod wsutil;
mod connection;
mod connection_connect_wait;
mod connection_handle_check;
mod connection_handle_read;
mod connection_handle_write;
mod connection_handle_delete;
mod connection_lost;
mod connection_debug;
mod conn_runtime;
mod conn_debug;
mod subroute;
mod state;
mod constants;
mod context_dialer;
mod connection_params;
mod into_err;
mod handler_answer;
mod outgoing;
mod write_loop_state;
mod debug_arg;
mod ws_writer;
mod out_backlog;

pub use grid_err::GridErr;
pub use grid_log::err_disconnected;
pub(crate) use grid_log::{grid_log_if, grid_log_once_if, new_connection, peer_went_away, unix_nano_now};
pub use map_of::MapOf;
pub use wait_group::WaitGroup;
pub(crate) use conn_handle::ConnHandle;
pub(crate) use conn_writer_ref::ConnWriterRef;
pub use connection::Connection;
pub use conn_runtime::ConnRuntime;
pub(crate) use conn_debug::ConnDebug;
pub use subroute::Subroute;
pub(crate) use state::State;
pub(crate) use constants::{
    DEFAULT_OUT_QUEUE, MAX_DEADLINE, READ_BUFFER_SIZE, STATE_UNCONNECTED, WRITE_BUFFER_SIZE,
};
pub use constants::{CONN_PING_INTERVAL, CONN_WRITE_TIMEOUT, DEFAULT_DIAL_TIMEOUT, STATE_CONNECTED};
pub use context_dialer::ContextDialer;
pub(crate) use connection_params::ConnectionParams;
pub use into_err::IntoErr;
pub use debug_arg::DebugArg;
pub(crate) use ws_writer::WsWriter;
pub(crate) use out_backlog::OutBacklog;


#[cfg(test)]
mod cut_stream_tests;
#[cfg(test)]
mod late_call_tests;
#[cfg(test)]
mod lost_connection_tests;
#[cfg(test)]
mod reconnect_lock_tests;
#[cfg(test)]
mod wire_failures_tests;
