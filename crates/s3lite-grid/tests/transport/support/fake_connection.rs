use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::support::constants::TIMEOUT;
use crate::support::read_frame::unpack;
use crate::support::wire::Wire;

pub struct FakeConnection {
    pub stream: Box<dyn Wire>,
    pub request: ConnectReq,
    pub(super) queued: std::collections::VecDeque<Message>,
}

impl FakeConnection {
// Reads the connect message of the manager.
    pub async fn read_connect(&mut self) {
        let (data, _) = tokio::time::timeout(TIMEOUT, wsutil::read_client_data(&mut self.stream)).await.expect("connect message").unwrap();
        let mut message = Message::default();
        message.parse(&data).unwrap();
        assert_eq!(message.op, OP_CONNECT);
        self.request.unmarshal_msg(message.payload.as_deref().unwrap()).unwrap();
    }

pub async fn answer_connect(&mut self, accepted: bool, reason: &str) {
        let response = ConnectResp { id: [3u8; 16], accepted, rejected_reason: reason.to_string() };
        let payload = response.marshal_msg(Vec::new()).unwrap();
        self.send(Message { op: OP_CONNECT_RESPONSE, payload: Some(payload), ..Default::default() }).await;
    }

pub async fn send(&mut self, message: Message) {
        self.send_bytes(message.marshal_msg(Vec::new()).unwrap()).await;
    }

pub async fn send_bytes(&mut self, frame: Vec<u8>) {
        wsutil::write_message(&mut self.stream, ws::STATE_SERVER_SIDE, ws::OP_BINARY, frame).await.unwrap();
    }

pub async fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

// The next message of the manager that satisfies `wanted` (merged messages are unpacked, the others are skipped).
    pub async fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        loop {
            if let Some(index) = self.queued.iter().position(&wanted) {
                return self.queued.remove(index).unwrap();
            }
            let (data, _op) = match tokio::time::timeout(TIMEOUT, wsutil::read_client_data(&mut self.stream)).await {
                Ok(frame) => frame.unwrap(),
                Err(_) => panic!("no frame within 5s; waiting messages: {:?}", self.queued.iter().map(|message| format!("{}#{}", message.op, message.mux_id)).collect::<Vec<_>>()),
            };
            self.queued.extend(unpack(&data));
        }
    }
}
