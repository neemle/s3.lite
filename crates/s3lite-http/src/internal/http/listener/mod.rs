//! PORT OF go-src/internal/http/listener.go (194 lines)

#![warn(unused_must_use)]

mod raw_conn;
mod control_fn;
mod raw_listen;
mod idle_state;
mod idle_handle;
mod idle_conn;
mod accepted_conn;
mod accept_result;
mod http_listener;
mod listener_factory;
mod tcp_options;

pub(crate) use raw_conn::RawConn;
pub(crate) use control_fn::ControlFn;
pub(crate) use raw_listen::{new_socket, raw_conn_of};
pub use raw_listen::new_http_listener;
pub(crate) use idle_state::IdleState;
pub use idle_handle::IdleHandle;
pub use idle_conn::IdleConn;
pub use accepted_conn::AcceptedConn;
pub(crate) use accept_result::AcceptResult;
pub use http_listener::HttpListener;
pub use listener_factory::{ListenerFactory, TcpListenerFactory};
pub use tcp_options::TCPOptions;

