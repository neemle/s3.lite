use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::support::constants::TIMEOUT;
use crate::support::read_frame::{read_head, unpack, upgrade_request};
use crate::support::server_under_test::ServerUnderTest;
use crate::support::connect_as::ConnectAs;

// A websocket client that is connected to a manager and has been accepted.
pub struct RawPeer {
    pub stream: TcpStream,
    pub response: ConnectResp,
    queued: std::collections::VecDeque<Message>,
}

impl RawPeer {
// The websocket upgrade only; nothing is sent after it.
    pub async fn upgraded(sut: &ServerUnderTest) -> TcpStream {
        let mut stream = TcpStream::connect(&sut.address).await.unwrap();
        stream.write_all(upgrade_request(&sut.address, "dGhlIHNhbXBsZSBub25jZQ==").as_bytes()).await.unwrap();
        let head = read_head(&mut stream).await;
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        stream
    }

pub fn from_stream(stream: TcpStream) -> RawPeer {
        RawPeer { stream, response: ConnectResp::default(), queued: Default::default() }
    }

pub async fn connect(sut: &ServerUnderTest) -> RawPeer {
        Self::connect_as(sut, ConnectAs::peer(sut)).await
    }

pub async fn connect_as(sut: &ServerUnderTest, who: ConnectAs) -> RawPeer {
        let mut stream = Self::upgraded(sut).await;
        let request = ConnectReq { id: who.id, host: who.host, time: who.time, token: who.token };
        let frame = Message { op: OP_CONNECT, payload: Some(request.marshal_msg(Vec::new()).unwrap()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
        wsutil::write_message(&mut stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
        let mut peer = RawPeer::from_stream(stream);
        let message = peer.next(|message| message.op == OP_CONNECT_RESPONSE).await;
        peer.response.unmarshal_msg(message.payload.as_deref().unwrap()).unwrap();
        peer
    }

pub async fn send(&mut self, message: Message) {
        self.send_bytes(message.marshal_msg(Vec::new()).unwrap()).await;
    }

pub async fn send_bytes(&mut self, frame: Vec<u8>) {
        wsutil::write_message(&mut self.stream, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, frame).await.unwrap();
    }

// Writes bytes as they are, a websocket frame header included.
    pub async fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

pub async fn request(&mut self, mux_id: u64, handler: HandlerID, payload: &[u8]) {
        self.send(Message { op: OP_REQUEST, mux_id, handler, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(payload.to_vec()), ..Default::default() }).await;
    }

pub async fn connect_mux(&mut self, mux_id: u64, handler: HandlerID, payload: &[u8]) {
        self.send(Message { op: OP_CONNECT_MUX, mux_id, handler, flags: FLAG_EOF, payload: Some(payload.to_vec()), ..Default::default() }).await;
    }

// The next message of the manager that satisfies `wanted` (merged messages are unpacked, the others are skipped).
    pub async fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        loop {
            if let Some(index) = self.queued.iter().position(&wanted) {
                return self.queued.remove(index).unwrap();
            }
            let (data, _op) = match tokio::time::timeout(TIMEOUT, wsutil::read_data(&mut self.stream, ws::STATE_CLIENT_SIDE)).await {
                Ok(frame) => frame.unwrap(),
                Err(_) => panic!("no frame within 5s; waiting messages: {:?}", self.queued.iter().map(|message| format!("{}#{}", message.op, message.mux_id)).collect::<Vec<_>>()),
            };
            self.queued.extend(unpack(&data));
        }
    }

// The messages of a merged message: header, then each message as a msgp bin.
    pub fn merged(messages: &[Message]) -> Vec<u8> {
        let mut wire = Message { op: OP_MERGED, seq: messages.len() as u32, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
        for message in messages {
            wire = s3lite_msgp::append_bytes(wire, &message.marshal_msg(Vec::new()).unwrap());
        }
        wire
    }

// True when the manager closed the connection (end of stream) within the timeout.
    pub async fn closed_by_server(&mut self) -> bool {
        let mut buffer = [0u8; 4096];
        loop {
            match tokio::time::timeout(TIMEOUT, self.stream.read(&mut buffer)).await {
                Ok(Ok(0)) | Ok(Err(_)) => return true,
                Ok(Ok(_)) => continue,
                Err(_) => return false,
            }
        }
    }
}
