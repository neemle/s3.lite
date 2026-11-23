//! A tiny scripted HTTP/1.1 server used as the S3 endpoint of the client tests.
//!
//! The handler closure sees every parsed request and answers with a canned [`Resp`]; all requests are
//! recorded so tests can assert on the exact method, path, query, headers and body the client sent.

mod req;
mod resp;
mod handler;
mod fake;
mod request_log;
mod accept_head;

pub use req::Req;
pub use resp::Resp;
pub(crate) use handler::Handler;
pub use fake::Fake;
pub(crate) use request_log::RequestLog;
pub(crate) use accept_head::serve;

use accept_head::{accept_early, accept_loop};
