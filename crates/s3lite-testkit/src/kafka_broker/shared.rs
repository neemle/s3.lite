use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use crate::kafka_broker::broker_settings::BrokerSettings;
use crate::kafka_broker::observed::Observed;

pub(super) struct Shared {
    pub(super) settings: BrokerSettings,
    pub(super) port: u16,
    pub(super) observed: Mutex<Observed>,
    /// The tasks that serve the open connections.
    pub(super) connections: Mutex<Vec<JoinHandle<()>>>,
}
