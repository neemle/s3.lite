use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::scripted_http::Req;
use crate::scripted_http::Resp;

pub(crate) type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;
