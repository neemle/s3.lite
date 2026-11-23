use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use crate::kafka_broker::constants::NO_ERROR;

/// What the fake broker is told to do.
#[derive(Clone)]
pub struct BrokerSettings {
    /// Topic name and partition count of every topic the broker knows.
    pub topics: Vec<(String, i32)>,
    /// `(user, password)` the PLAIN mechanism accepts; None accepts every login.
    pub plain_login: Option<(String, String)>,
    /// Error code answered for every produced partition (0 is success).
    pub produce_error: i16,
    /// Host the metadata names for the broker itself (the name a TLS certificate has to match).
    pub advertised_host: String,
    /// Port the metadata names for the broker itself; None is the port the broker listens on.
    pub advertised_port: Option<u16>,
    /// Serve TLS with this configuration instead of plain TCP.
    pub tls: Option<Arc<rustls::ServerConfig>>,
}

impl Default for BrokerSettings {
    fn default() -> BrokerSettings {
        BrokerSettings { topics: Vec::new(), plain_login: None, produce_error: NO_ERROR, advertised_host: "127.0.0.1".to_string(), advertised_port: None, tls: None }
    }
}
