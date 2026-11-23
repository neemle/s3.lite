use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use crate::amqp_target::published::Published;
use crate::amqp_target::behaviour::Behaviour;
use crate::amqp_target::an_error::{close_channel, close_connection, long_string, long_string_at, method, read_frame, short_string_at};
use crate::amqp_target::pending::Pending;

/// One broker connection: the handshake state and the publish being assembled from its content frames.
pub(super) struct Session<'a> {
    pub(super) connection: TcpStream,
    pub(super) published: &'a Mutex<Vec<Published>>,
    pub(super) logins: &'a Mutex<Vec<(Vec<u8>, String)>>,
    pub(super) exchanges: &'a Mutex<Vec<(String, String)>>,
    pub(super) behaviour: &'a Mutex<Behaviour>,
    pub(super) response: Vec<u8>,
    pub(super) pending: Option<Pending>,
    pub(super) confirms: bool,
    pub(super) delivery_tags: std::collections::HashMap<u16, u64>,
}

impl Session<'_> {
/// Reads the protocol header and offers the PLAIN mechanism; false when the client is gone.
    fn handshake(&mut self) -> bool {
        let mut protocol_header = [0_u8; 8];
        if self.connection.read_exact(&mut protocol_header).is_err() {
            return false;
        }
        let mut start = vec![0, 9];
        start.extend_from_slice(&0_u32.to_be_bytes());
        start.extend(long_string("PLAIN"));
        start.extend(long_string("en_US"));
        self.connection.write_all(&method(0, 10, 10, &start)).is_ok()
    }

pub(super) fn run(&mut self) {
        if !self.handshake() {
            return;
        }
        while let Some((kind, channel, payload)) = read_frame(&mut self.connection) {
            let Some(answers) = self.handle_frame(kind, channel, &payload) else {
                return;
            };
            if !answers.is_empty() && self.connection.write_all(&answers).is_err() {
                return;
            }
        }
    }

/// The bytes to answer with, or `None` when the connection is closed.
    fn handle_frame(&mut self, kind: u8, channel: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let mut answers: Vec<u8> = Vec::new();
        match kind {
            1 => self.handle_method(channel, payload, &mut answers)?,
            2 => self.record_content_header(payload),
            3 => self.record_content_body(payload),
            _ => {}
        }
        self.complete_publish(channel, &mut answers);
        Some(answers)
    }

fn handle_method(&mut self, channel: u16, payload: &[u8], answers: &mut Vec<u8>) -> Option<()> {
        let (class, number) = (u16::from_be_bytes([payload[0], payload[1]]), u16::from_be_bytes([payload[2], payload[3]]));
        let arguments = &payload[4..];
        match class {
            10 => self.handle_connection_method(number, arguments, answers)?,
            _ => self.handle_channel_method(channel, (class, number), arguments, answers),
        }
        Some(())
    }

fn handle_connection_method(&mut self, number: u16, arguments: &[u8], answers: &mut Vec<u8>) -> Option<()> {
        match number {
            11 => self.start_ok(arguments, answers),
            40 => {
                self.logins.lock().push((self.response.clone(), short_string_at(arguments, 0).0));
                answers.extend(method(0, 10, 41, &[0]));
            }
            50 => {
                let _ = self.connection.write_all(&method(0, 10, 51, &[]));
                return None;
            }
            _ => {}
        }
        Some(())
    }

/// StartOk: client properties (table), mechanism, response, locale.
    fn start_ok(&mut self, arguments: &[u8], answers: &mut Vec<u8>) {
        let (_, at) = long_string_at(arguments, 0);
        let (_, at) = short_string_at(arguments, at);
        self.response = long_string_at(arguments, at).0;
        let mut tune = 2047_u16.to_be_bytes().to_vec();
        tune.extend_from_slice(&131_072_u32.to_be_bytes());
        tune.extend_from_slice(&0_u16.to_be_bytes());
        answers.extend(method(0, 10, 30, &tune));
    }

fn handle_channel_method(&mut self, channel: u16, key: (u16, u16), arguments: &[u8], answers: &mut Vec<u8>) {
        match key {
            (20, 10) if self.behaviour.lock().refuse_channels => answers.extend(close_connection()),
            (20, 10) => answers.extend(method(channel, 20, 11, &long_string(""))),
            (20, 40) => answers.extend(method(channel, 20, 41, &[])),
            (40, 10) => self.declare_exchange(channel, arguments, answers),
            (85, 10) if self.behaviour.lock().refuse_confirms => answers.extend(close_channel(channel, (85, 10))),
            (85, 10) => {
                self.confirms = true;
                answers.extend(method(channel, 85, 11, &[]));
            }
            (60, 40) => self.begin_publish(arguments),
            _ => {}
        }
    }

fn declare_exchange(&mut self, channel: u16, arguments: &[u8], answers: &mut Vec<u8>) {
        let (name, at) = short_string_at(arguments, 2);
        let (kind_name, at) = short_string_at(arguments, at);
        let no_wait = arguments[at] & 0x10 != 0;
        self.exchanges.lock().push((name, kind_name));
        if self.behaviour.lock().refuse_exchange {
            answers.extend(close_channel(channel, (40, 10)));
        } else if !no_wait {
            answers.extend(method(channel, 40, 11, &[]));
        }
    }

fn begin_publish(&mut self, arguments: &[u8]) {
        let (exchange, at) = short_string_at(arguments, 2);
        let (routing_key, _) = short_string_at(arguments, at);
        self.pending = Some(Pending { exchange, routing_key, header: Vec::new(), size: 0, body: Vec::new() });
    }

fn record_content_header(&mut self, payload: &[u8]) {
        if let Some(current) = self.pending.as_mut() {
            current.size = u64::from_be_bytes(payload[4..12].try_into().unwrap()) as usize;
            current.header = payload.to_vec();
        }
    }

fn record_content_body(&mut self, payload: &[u8]) {
        if let Some(current) = self.pending.as_mut() {
            current.body.extend_from_slice(payload);
        }
    }

/// Records the publish once its header and all of its body arrived and answers it when confirms are on.
    fn complete_publish(&mut self, channel: u16, answers: &mut Vec<u8>) {
        let complete = self.pending.as_ref().is_some_and(|current| !current.header.is_empty() && current.body.len() >= current.size);
        if !complete {
            return;
        }
        let done = self.pending.take().unwrap();
        self.published.lock().push(Published { exchange: done.exchange, routing_key: done.routing_key, body: done.body, header: done.header });
        if self.confirms {
            answers.extend(self.confirmation(channel));
        }
    }

/// The basic.ack (or basic.nack) for the next delivery tag of the channel.
    fn confirmation(&mut self, channel: u16) -> Vec<u8> {
        let tag = self.delivery_tags.entry(channel).or_insert(0);
        *tag += 1;
        let mut confirmation = tag.to_be_bytes().to_vec();
        confirmation.push(0);
        let number = if self.behaviour.lock().nack { 120 } else { 80 };
        method(channel, 60, number, &confirmation)
    }
}
