use crate::internal::store::StoreError;
use crate::prelude::Result;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
#[cfg(feature = "nsq")]
use crate::internal::event::target::nsq::nsq_functions::publish_message;

#[cfg(all(test, feature = "nsq"))]
#[path = "nsq_producer_tests.rs"]
mod tests;

// nsq.Producer
// github.com/nsqio/go-nsq has no Rust client: a minimal TCP (V2 protocol) producer is implemented here (PUB / NOP).
// There is no TLS upgrade (IDENTIFY tls_v1), so `NSQArgs::ensure_valid` refuses `tls`.
#[cfg(feature = "nsq")]
pub struct NSQProducer<S = TcpStream> {
    pub addr: String,
    pub conn: Mutex<Option<S>>,
    dial: Box<dyn Fn(&str) -> Result<S> + Send + Sync>,
    // Checked and set only while holding conn, to serialize stop with the connection exchange.
    stopped: AtomicBool,
}

#[cfg(feature = "nsq")]
impl NSQProducer {
// nsq.NewProducer(addr, config): the connection is made with the first command
    pub fn new(address: &str) -> NSQProducer {
        Self::with_dial(address, dial)
    }
}

#[cfg(feature = "nsq")]
fn dial(address: &str) -> Result<TcpStream> {
    TcpStream::connect(address)
        .and_then(|stream| stream.set_read_timeout(Some(Duration::from_mins(1))).map(|()| stream))
        .and_then(|stream| stream.set_write_timeout(Some(Duration::from_secs(1))).map(|()| stream))
        .map_err(Into::into)
}

#[cfg(feature = "nsq")]
impl<S: Read + Write> NSQProducer<S> {
    fn with_dial(address: &str, dial: impl Fn(&str) -> Result<S> + Send + Sync + 'static) -> Self {
        Self { addr: address.to_string(), conn: Mutex::new(None), dial: Box::new(dial), stopped: AtomicBool::new(false) }
    }

    fn connect(&self, slot: &mut Option<S>) -> Result<()> {
        if self.stopped.load(Ordering::Relaxed) {
            return Err(StoreError::NotConnected.into());
        }
        if slot.is_some() {
            return Ok(());
        }
        let mut stream = (self.dial)(&self.addr)?;
        stream.write_all(b"  V2")?;
        *slot = Some(stream);
        Ok(())
    }

// Ping causes the Producer to connect to it's configured nsqd (if not already
    // connected) and send a `Nop` command, returning any error that might occur.
    pub(crate) fn ping(&self) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection).and_then(|()| {
            connection.as_mut().unwrap().write_all(b"NOP
").map_err(|error| {
                *connection = None;
                error.into()
            })
        })
    }

// Publish synchronously publishes a message body to the specified topic, returning
    // an error if publish failed
    pub fn publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection).and_then(|()| {
            let stream = connection.as_mut().unwrap();
            // a connection that failed in the middle of the exchange is dropped
            let outcome = publish_message(stream, topic, body);
            outcome.unwrap_or_else(|error| {
                *connection = None;
                Err(error.into())
            })
        })
    }

// Stop initiates a graceful stop of the Producer (permanent)
    pub fn stop(&self) {
        let mut slot = self.conn.lock().unwrap();
        self.stopped.store(true, Ordering::Relaxed);
        *slot = None;
    }
}

#[cfg(all(test, feature = "nsq"))]
#[path = "nsq_socket_tests.rs"]
mod socket_tests;
