use s3lite_msgp as msgp;
use crate::internal::grid::grid::MAX_MERGE_MESSAGES;
use crate::internal::grid::msg::{Message, OP_MERGED, OP_PING, PingMsg, encoded};
use std::time::Duration;
use s3lite_types::cmd::byte_pool::put_byte_buffer;
use crate::internal::grid::connection::ws;
use crate::internal::grid::connection::WRITE_BUFFER_SIZE;
use crate::internal::grid::connection::WsWriter;

// State the write loop keeps between iterations.
pub(super) struct WriteLoopState {
    // defer ping.Stop() => dropped
    pub(super) ping: tokio::time::Interval,
    pub(super) ping_intv: Duration,
    pub(super) ping_frame: Message,
    pub(super) queue: Vec<Vec<u8>>,
    pub(super) queue_size: usize,
    pub(super) buf: Vec<u8>,
    pub(super) wsw: WsWriter,
    // Merge buffer to keep between calls
    pub(super) merged: Vec<u8>,
}

impl WriteLoopState {
pub(super) fn new(ping_intv: Duration) -> Self {
        Self {
            ping: tokio::time::interval_at(tokio::time::Instant::now() + ping_intv, ping_intv),
            ping_intv,
            ping_frame: Message {
                op: OP_PING,
                deadline_ms: ping_intv.as_millis() as u32,
                payload: Some(vec![0u8; PingMsg::default().msgsize()]),
                ..Default::default()
            },
            queue: Vec::with_capacity(MAX_MERGE_MESSAGES),
            queue_size: 0,
            buf: Vec::new(),
            wsw: WsWriter { tmp: [0u8; ws::MAX_HEADER_SIZE] },
            merged: Vec::with_capacity(WRITE_BUFFER_SIZE),
        }
    }

// Packs the queued messages into one OpMerged message in `merged`.
    pub(super) fn merge_queued(&mut self) {
        self.merged.truncate(0);
        let message = Message { op: OP_MERGED, seq: self.queue.len() as u32, ..Default::default() };
        self.merged = encoded(&message, std::mem::take(&mut self.merged));
        // Append as byte slices.
        for queued in self.queue.drain(..) {
            self.merged = msgp::append_bytes(std::mem::take(&mut self.merged), &queued);
            put_byte_buffer(queued);
        }
        self.queue_size = 0;
    }
}
