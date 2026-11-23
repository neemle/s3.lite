use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::scripted_http::req::Req;

/// The log of the requests a [`Fake`] has received, shared with the tasks that serve them.
pub(crate) type RequestLog = Arc<Mutex<Vec<Req>>>;
