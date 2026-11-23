use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::scripted_http::req::Req;
use crate::scripted_http::resp::Resp;

pub(crate) type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;
