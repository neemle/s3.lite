//! The shim `ResponseWriter` of the bridge: streams the handler output to hyper through a bounded channel, so a slow
//! client slows the handler down instead of buffering the whole response in memory.
use crate::vendor::net_http as nh;
use anyhow::{Result, anyhow};
use futures::future::BoxFuture;
use nh::ResponseWriter as _;
use s3lite_http::internal::http::ConnMeta;

/// The channel carries the reply head once, then the body chunks.
pub(super) type Head = (i32, nh::Header);

pub(super) struct chanResponseWriter {
    pub header: nh::Header,
    pub wroteHeader: bool,
    pub head_tx: Option<tokio::sync::oneshot::Sender<Head>>,
    body_tx: tokio::sync::mpsc::Sender<bytes::Bytes>,
    meta: ConnMeta,
    // net/http sniffs the Content-Type from the first body bytes when the handler set none: the reply head waits for
    // the first Write (or Flush / handler return) in that case.
    pub pending: Option<Head>,
    // Chunks a synchronous Write could not hand to the full channel. A sync fn cannot wait for room (no block_on: that
    // would park a runtime worker, and on a 1-worker runtime nobody would be left to drain the channel), so it queues
    // here, behind everything older. The async paths (WriteAsync, the end of the request) wait for room and drain it.
    spill: spillQueue,
}

// maxSpillBytes - how much a sync Write may queue before it has to wait (see writeBody).
const maxSpillBytes: usize = 8 << 20;

// spillQueue - FIFO of body chunks with a running byte count.
#[derive(Default)]
struct spillQueue {
    q: std::collections::VecDeque<bytes::Bytes>,
    bytes: usize,
}

impl spillQueue {
    fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    fn push_back(&mut self, c: bytes::Bytes) {
        self.bytes += c.len();
        self.q.push_back(c);
    }
    fn push_front(&mut self, c: bytes::Bytes) {
        self.bytes += c.len();
        self.q.push_front(c);
    }
    fn pop_front(&mut self) -> Option<bytes::Bytes> {
        let c = self.q.pop_front()?;
        self.bytes -= c.len();
        Some(c)
    }
    fn clear(&mut self) {
        self.q.clear();
        self.bytes = 0;
    }
}

/// The two ends of the body channel and the head slot a writer is built from.
pub(super) struct WriterParts {
    pub head_tx: tokio::sync::oneshot::Sender<Head>,
    pub body_tx: tokio::sync::mpsc::Sender<bytes::Bytes>,
    pub meta: ConnMeta,
}

impl chanResponseWriter {
    pub(super) fn new(p: WriterParts) -> chanResponseWriter {
        chanResponseWriter {
            header: nh::Header::new(),
            wroteHeader: false,
            head_tx: Some(p.head_tx),
            body_tx: p.body_tx,
            meta: p.meta,
            pending: None,
            spill: Default::default(),
        }
    }

    // sendPending - sends the reply head that WriteHeader held back for content sniffing.
    pub(super) fn sendPending(&mut self, firstBody: &[u8]) {
        if let Some((code, mut hdr)) = self.pending.take() {
            if !firstBody.is_empty() {
                hdr.Set("Content-Type", &nh::DetectContentType(firstBody));
            }
            if let Some(tx) = self.head_tx.take() {
                let _ = tx.send((code, hdr));
            }
        }
    }

    // beginWrite - the part of Write that precedes the body bytes: the implicit WriteHeader(200) and the reply head.
    fn beginWrite(&mut self, b: &[u8]) {
        if !self.wroteHeader {
            self.WriteHeader(200);
        }
        self.sendPending(b);
    }

    // trySpilled - hands queued chunks to the channel, oldest first, as far as it has room. Err: the client is gone.
    fn trySpilled(&mut self) -> Result<()> {
        use tokio::sync::mpsc::error::TrySendError;
        while let Some(chunk) = self.spill.pop_front() {
            match self.body_tx.try_send(chunk) {
                Ok(()) => {}
                Err(TrySendError::Full(chunk)) => {
                    self.spill.push_front(chunk);
                    return Ok(());
                }
                Err(TrySendError::Closed(_)) => {
                    self.spill.clear();
                    return Err(anyhow!("write: broken pipe"));
                }
            }
        }
        Ok(())
    }

    // drainSpilled - waits (async, back-pressured) until every queued chunk is in the channel. A chunk leaves the queue
    // only once there is room for it, so dropping the future never loses or reorders data.
    pub(super) async fn drainSpilled(&mut self) -> Result<()> {
        while !self.spill.is_empty() {
            let Ok(permit) = self.body_tx.reserve().await else {
                self.spill.clear();
                return Err(anyhow!("write: broken pipe"));
            };
            if let Some(chunk) = self.spill.pop_front() {
                permit.send(chunk);
            }
        }
        Ok(())
    }

    // writeBody - Write for sync callers: the chunk goes to the channel, or behind the queued ones when it is full. A sync
    // fn cannot wait without holding its thread, so the queue absorbs up to maxSpillBytes; a caller that is still
    // ahead of the client beyond that (a sync loop, e.g. the s3select message writer) waits through the forced-sync
    // adapter util::block_on, like Go's blocked Write. Async handlers use WriteAsync and never get here.
    fn writeBody(&mut self, mut chunk: bytes::Bytes) -> Result<()> {
        use tokio::sync::mpsc::error::TrySendError;
        self.trySpilled()?;
        if self.spill.is_empty() {
            match self.body_tx.try_send(chunk) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return Err(anyhow!("write: broken pipe")),
                Err(TrySendError::Full(c)) => chunk = c,
            }
        }
        let over = self.spill.bytes + chunk.len() > maxSpillBytes;
        self.spill.push_back(chunk);
        if over {
            return s3lite_rt::block_on(self.drainSpilled());
        }
        Ok(())
    }

    // writeBodyAsync - Go's blocking channel send: waits for room instead of queueing, so a slow client slows the
    // handler down (and only this task: the worker thread is free to run others meanwhile).
    async fn writeBodyAsync(&mut self, b: &[u8]) -> Result<usize> {
        self.beginWrite(b);
        self.drainSpilled().await?;
        if !b.is_empty() {
            let Ok(permit) = self.body_tx.reserve().await else {
                return Err(anyhow!("write: broken pipe"));
            };
            permit.send(bytes::Bytes::copy_from_slice(b));
        }
        Ok(b.len())
    }
}

impl nh::ResponseWriter for chanResponseWriter {
    fn Header(&mut self) -> &mut nh::Header {
        &mut self.header
    }
    fn HeaderSnapshot(&self) -> Option<nh::Header> {
        Some(self.header.clone())
    }
    fn Write(&mut self, b: &[u8]) -> Result<usize> {
        self.beginWrite(b);
        if !b.is_empty() {
            self.writeBody(bytes::Bytes::copy_from_slice(b))?;
        }
        Ok(b.len())
    }
    fn WriteAsync<'a>(&'a mut self, b: &'a [u8]) -> BoxFuture<'a, Result<usize>> {
        Box::pin(self.writeBodyAsync(b))
    }
    fn WriteHeader(&mut self, statusCode: i32) {
        if self.wroteHeader {
            return;
        }
        self.wroteHeader = true;
        let hdr = self.header.Clone();
        // net/http: bodyAllowedForStatus && no Content-Type && no Content-Encoding && no Transfer-Encoding -> sniff
        let bodyAllowed = !((100..200).contains(&statusCode) || statusCode == 204 || statusCode == 304);
        if bodyAllowed && !hdr.Has("Content-Type") && hdr.Get("Content-Encoding").is_empty() && !hdr.Has("Transfer-Encoding") {
            self.pending = Some((statusCode, hdr));
            return;
        }
        if let Some(tx) = self.head_tx.take() {
            let _ = tx.send((statusCode, hdr));
        }
    }
    fn as_flusher(&mut self) -> Option<&mut dyn nh::Flusher> {
        Some(self)
    }
    fn as_upgrader(&mut self) -> Option<&mut dyn nh::ConnUpgrader> {
        Some(self)
    }
}

impl nh::ConnUpgrader for chanResponseWriter {
    // Answers 101 (hyper switches the connection to "upgraded" once the reply is written, and the server then hands
    // the transport to the waiting future).
    fn Upgrade(&mut self) -> Result<BoxFuture<'static, Result<nh::UpgradedConn>>> {
        if self.wroteHeader {
            return Err(anyhow!("http: reply already started"));
        }
        let rx = self.meta.take_upgrade()?;
        nh::ResponseWriter::WriteHeader(self, 101);
        Ok(Box::pin(async move {
            let up = rx.await.map_err(|_| anyhow!("http: connection closed before the upgrade completed"))?;
            Ok(nh::UpgradedConn { io: Box::new(up.io), buffered: up.buffered })
        }))
    }
}

impl nh::Flusher for chanResponseWriter {
    fn Flush(&mut self) {
        if !self.wroteHeader {
            nh::ResponseWriter::WriteHeader(self, 200);
        }
        self.sendPending(&[]);
        let _ = self.trySpilled(); // a gone client shows on the next Write
    }
}
