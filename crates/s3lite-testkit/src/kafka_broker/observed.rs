use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use crate::kafka_broker::produced_message::ProducedMessage;

#[derive(Default)]
pub(super) struct Observed {
    pub(super) produced: Vec<ProducedMessage>,
    pub(super) mechanisms: Vec<String>,
}
