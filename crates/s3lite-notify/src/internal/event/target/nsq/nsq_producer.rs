use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::io::{Read, Write};
use std::path::Path;
#[cfg(feature = "nsq")]
use crate::internal::event::target::nsq::nsq_functions::read_reply;

// nsq.Producer
// github.com/nsqio/go-nsq has no Rust client: a minimal TCP (V2 protocol) producer is implemented here (PUB / NOP).
// There is no TLS upgrade (IDENTIFY tls_v1), so `NSQArgs::ensure_valid` refuses `tls`.
#[cfg(feature = "nsq")]
pub struct NSQProducer {
    pub addr: String,
    pub conn: std::sync::Mutex<Option<std::net::TcpStream>>,
}

#[cfg(feature = "nsq")]
impl NSQProducer {
// nsq.NewProducer(addr, config): the connection is made with the first command
    pub fn new(address: &str) -> NSQProducer {
        NSQProducer { addr: address.to_string(), conn: std::sync::Mutex::new(None) }
    }

fn connect(&self, slot: &mut Option<std::net::TcpStream>) -> Result<()> {
        if slot.is_some() {
            return Ok(());
        }
        std::net::TcpStream::connect(&self.addr)
            .and_then(|stream| {
                stream
                    .set_read_timeout(Some(Duration::from_mins(1)))
                    .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(1))))
                    .and_then(|()| (&stream).write_all(b"  V2"))
                    .map(|()| stream)
            })
            .map(|stream| *slot = Some(stream))
            .map_err(Error::from)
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
            let mut buffer: Vec<u8> = Vec::new();
            buffer.extend_from_slice(format!("PUB {topic}
").as_bytes());
            buffer.extend_from_slice(&(body.len() as u32).to_be_bytes());
            buffer.extend_from_slice(body);
            let stream = connection.as_mut().unwrap();
            // a connection that failed in the middle of the exchange is dropped
            let outcome = stream.write_all(&buffer).and_then(|()| read_reply(stream));
            outcome.unwrap_or_else(|error| {
                *connection = None;
                Err(error.into())
            })
        })
    }

// Stop initiates a graceful stop of the Producer (permanent)
    pub fn stop(&self) {
        *self.conn.lock().unwrap() = None;
    }
}
