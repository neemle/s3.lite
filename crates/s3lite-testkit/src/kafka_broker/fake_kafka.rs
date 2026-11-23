use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use crate::kafka_broker::broker_settings::BrokerSettings;
use crate::kafka_broker::produced_message::ProducedMessage;
use crate::kafka_broker::observed::Observed;
use crate::kafka_broker::shared::Shared;
use crate::kafka_broker::serve_sasl::accept_loop;

/// A running fake broker; it stops when dropped.
pub struct FakeKafka {
    address: String,
    shared: Arc<Shared>,
    acceptor: JoinHandle<()>,
}

impl FakeKafka {
/// Binds a free port on 127.0.0.1 and starts serving.
    pub async fn start(settings: BrokerSettings) -> FakeKafka {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("the loopback address binds");
        let port = listener.local_addr().expect("a bound listener has an address").port();
        let shared = Arc::new(Shared { settings, port, observed: Mutex::new(Observed::default()), connections: Mutex::new(Vec::new()) });
        let acceptor = tokio::spawn(accept_loop(listener, shared.clone()));
        FakeKafka { address: format!("127.0.0.1:{port}"), shared, acceptor }
    }

/// `host:port` of the broker, for the bootstrap list of a producer.
    pub fn address(&self) -> &str {
        &self.address
    }

/// Every message produced so far, in arrival order.
    pub fn produced(&self) -> Vec<ProducedMessage> {
        self.shared.observed.lock().expect("the observation lock is not poisoned").produced.clone()
    }

/// Stops listening and drops every open connection (the broker went away).
    pub fn shutdown(&self) {
        self.acceptor.abort();
        for connection in self.shared.connections.lock().expect("the connection list is not poisoned").drain(..) {
            connection.abort();
        }
    }

/// The SASL mechanisms clients asked for, in arrival order.
    pub fn mechanisms(&self) -> Vec<String> {
        self.shared.observed.lock().expect("the observation lock is not poisoned").mechanisms.clone()
    }
}

impl Drop for FakeKafka {
    fn drop(&mut self) {
        self.shutdown();
    }
}
