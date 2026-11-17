//! Go package `internal/http`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod check_port_linux;
pub use check_port_linux::*;
mod close;
pub use close::*;
mod dial_dnscache;
pub use dial_dnscache::*;
mod dial_linux;
pub use dial_linux::*;
mod flush;
pub use flush::*;
mod headers;
pub use headers::*;
mod lambda_headers;
pub use lambda_headers::*;
mod listener;
pub use listener::*;
mod request_recorder;
pub use request_recorder::*;
mod response_recorder;
pub use response_recorder::*;
mod server;
pub use server::*;
mod transports;
pub use transports::*;
mod tlsconf;
pub use tlsconf::*;
mod tlsverify;
pub use tlsverify::*;
