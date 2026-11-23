//! PORT OF go-src/internal/grid/connection.go (1851 lines)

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

pub use grid_err::GridErr;
pub use grid_log::err_disconnected;
pub(crate) use grid_log::{grid_log_if, grid_log_if_not, grid_log_once_if, new_connection, unix_nano_now};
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
    DEFAULT_OUT_QUEUE, MAX_DEADLINE, READ_BUFFER_SIZE, STATE_CONNECTING, STATE_CONNECTION_ERROR,
    STATE_SHUTDOWN, STATE_UNCONNECTED, WRITE_BUFFER_SIZE,
};
pub use constants::{CONN_PING_INTERVAL, CONN_WRITE_TIMEOUT, DEFAULT_DIAL_TIMEOUT, STATE_CONNECTED};
pub use context_dialer::ContextDialer;
pub(crate) use connection_params::ConnectionParams;
pub use into_err::IntoErr;
pub use debug_arg::DebugArg;
pub(crate) use ws_writer::WsWriter;
pub(crate) use s3lite_msgp as msgp;

use grid_log::{answer_request, counting_hook, drain_out_queue, duration_arg, encode_frame, invalid_handler_text, is_secure_host, log_read_error, log_unless_net_down, marshal_ping_frame, payload_buffer, wait_until_true};
use encode_frame::{encode_frame_length};
use handler_answer::{HandlerAnswer};
use outgoing::{Outgoing};
use write_loop_state::{WriteLoopState};
