use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::support::server_under_test::ServerUnderTest;

// What a raw websocket client sends in the connect message.
pub struct ConnectAs {
    pub host: String,
    pub token: String,
    pub time: SystemTime,
    pub id: [u8; 16],
}

impl ConnectAs {
pub fn peer(sut: &ServerUnderTest) -> ConnectAs {
        ConnectAs { host: sut.peer.clone(), token: "debug".to_string(), time: SystemTime::now(), id: [7u8; 16] }
    }
}
