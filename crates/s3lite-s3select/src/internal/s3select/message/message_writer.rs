use parking_lot::Mutex as PMutex;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::ResponseSink;
use crate::internal::s3select::select::BUF_POOL;
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::Duration;
use std::io::Write;
use tokio::time::{Instant, interval_at};
use crate::internal::s3select::message::bytes_buffer::BytesBuffer;
use crate::internal::s3select::message::message_len::{new_error_message, new_progress_message, new_records_message, new_stats_message, next_progress_tick};
use crate::internal::s3select::message::constants::{BUF_LENGTH, CONTINUATION_MESSAGE, END_MESSAGE};
use crate::internal::s3select::message::progress_source::ProgressSource;

pub(crate) struct MessageWriter {
    pub writer: Arc<PMutex<ResponseSink>>,
    pub get_progress_func: Option<Box<dyn ProgressSource>>,
    pub bytes_returned: AtomicI64,

    pub payload_buffer: PMutex<Vec<u8>>,
    pub payload_buffer_index: AtomicUsize,
    // the records of the caller; None tells the writer that the caller finished with success (payloadCh is closed)
    pub payload_ch: mpsc::Sender<Option<BytesBuffer>>,

    pub fin_bytes_scanned: AtomicI64,
    pub fin_bytes_processed: AtomicI64,

    pub err_ch: mpsc::Sender<Vec<u8>>,
    // doneCh is "closed" when cancelled
    pub done_ch: CancellationToken,
}

impl MessageWriter {
pub fn write(&self, data: &[u8]) -> bool {
        let mut w = self.writer.lock();
        if w.write_all(data).is_err() {
            return false;
        }

        let _ = w.flush();
        true
    }

pub async fn start(self: Arc<Self>, mut payload_rx: mpsc::Receiver<Option<BytesBuffer>>, mut err_rx: mpsc::Receiver<Vec<u8>>) {
        let mut keep_alive_ticker = interval_at(Instant::now() + Duration::from_secs(1), Duration::from_secs(1));
        let mut progress_ticker = self
            .get_progress_func
            .is_some()
            .then(|| interval_at(Instant::now() + Duration::from_mins(1), Duration::from_mins(1)));
        let mut record_staging_ticker = interval_at(Instant::now() + Duration::from_millis(500), Duration::from_millis(500));

        // Exit conditions:
        //
        // 1. If a writer.write() returns false, select loop below exits and
        // closes `doneCh` to indicate to caller to also exit.
        //
        // 2. If caller (Evaluate()) has an error, it sends an error
        // message and waits for this go-routine to quit in
        // FinishWithError()
        //
        // 3. If caller is done, it waits for this go-routine to exit
        // in Finish()

        let mut quit_flag = false;
        while !quit_flag {
            // (the error of the caller goes first: the records that were sent before it are staged before it is written)
            quit_flag = tokio::select! {
                biased;
                Some(data) = err_rx.recv() => {
                    self.write_error_message(data, &mut payload_rx);
                    true
                }
                payload = payload_rx.recv() => self.handle_payload(payload.flatten()),
                _ = record_staging_ticker.tick() => !self.flush_records(),
                _ = keep_alive_ticker.tick() => !self.write(CONTINUATION_MESSAGE),
                _ = next_progress_tick(&mut progress_ticker) => !self.write_progress(),
            };
        }
        self.done_ch.cancel();

        drop(record_staging_ticker);
        drop(keep_alive_ticker);
        drop(progress_ticker);
    }

// The caller's error message (if it did send one) goes out after the records produced before it.
    fn write_error_message(&self, data: Vec<u8>, payload_rx: &mut mpsc::Receiver<Option<BytesBuffer>>) {
        // A record accepted by SendRecord may still be queued when the
        // error arrives, because select picks between the two channels
        // at random. Stage it first so every record produced before the
        // error precedes the error message instead of being dropped.
        while let Ok(Some(payload)) = payload_rx.try_recv() {
            if !self.stage_record(payload) {
                break;
            }
        }
        if self.flush_records() {
            self.write(&data);
        }
    }

// A record from the caller, or (None) the caller's signal that it finished with success;
    // reports whether the writer must quit.
    fn handle_payload(&self, payload: Option<BytesBuffer>) -> bool {
        match payload {
            // payloadCh is closed by caller to
            // indicate finish with success
            None => {
                self.write_stats_and_end();
                true
            }
            Some(payload) => !self.stage_record(payload),
        }
    }

// flushes the staged records, then writes the Stats message and the End message
    fn write_stats_and_end(&self) {
        if !self.flush_records() {
            return;
        }
        let bytes_returned = self.bytes_returned.load(Ordering::SeqCst);
        let stats = new_stats_message(
            self.fin_bytes_scanned.load(Ordering::SeqCst),
            self.fin_bytes_processed.load(Ordering::SeqCst),
            bytes_returned,
        );
        if self.write(&stats) {
            self.write(END_MESSAGE);
        }
    }

// writes a Progress message; false when the write failed
    fn write_progress(&self) -> bool {
        let (bytes_scanned, bytes_processed) = self.get_progress_func.as_ref().unwrap().bytes();
        let bytes_returned = self.bytes_returned.load(Ordering::SeqCst);
        self.write(&new_progress_message(bytes_scanned, bytes_processed, bytes_returned))
    }

/// stageRecord copies a record into the payload buffer, flushing whenever
    /// the buffer fills, and returns the buffer to the pool. It reports false when
    /// a flush failed.
    pub(crate) fn stage_record(&self, payload: BytesBuffer) -> bool {
        let mut payload = payload;
        let mut ret = true;
        while payload.length() > 0 {
            let copied_len = {
                let mut pb = self.payload_buffer.lock();
                let index = self.payload_buffer_index.load(Ordering::SeqCst);
                let source = payload.bytes();
                let n = std::cmp::min(pb.len() - index, source.len());
                pb[index..index + n].copy_from_slice(&source[..n]);
                n
            };
            self.payload_buffer_index.fetch_add(copied_len, Ordering::SeqCst);
            payload.next(copied_len);

            // If buffer is filled, flush it now!
            if *BUF_LENGTH - self.payload_buffer_index.load(Ordering::SeqCst) == 0
                && !self.flush_records() {
                    ret = false;
                    break;
                }
        }
        // defer bufPool.Put(payload)
        BUF_POOL.put(payload);
        ret
    }

/// Sends a single whole record.
    pub(crate) async fn send_record(&self, payload: BytesBuffer) -> Result<()> {
        // (the channel is closed once the writer is done: its receiver is dropped)
        self.payload_ch.send(Some(payload)).await.map_err(|_| anyhow!("messageWriter is done"))
    }

pub(crate) fn flush_records(&self) -> bool {
        let index = self.payload_buffer_index.load(Ordering::SeqCst);
        if index == 0 {
            return true;
        }
        let message = {
            let pb = self.payload_buffer.lock();
            new_records_message(&pb[0..index])
        };
        let result = self.write(&message);
        if result {
            self.bytes_returned.fetch_add(index as i64, Ordering::SeqCst);
            self.payload_buffer_index.store(0, Ordering::SeqCst);
        }
        result
    }

/// Finish is the last call to the message writer - it sends any
    /// remaining record payload, then sends statistics and finally the end
    /// message.
    pub async fn finish(&self, bytes_scanned: i64, bytes_processed: i64) -> Result<()> {
        if self.done_ch.is_cancelled() {
            return Err(anyhow!("messageWriter is done"));
        }
        self.fin_bytes_scanned.store(bytes_scanned, Ordering::SeqCst);
        self.fin_bytes_processed.store(bytes_processed, Ordering::SeqCst);
        // close(writer.payloadCh); the writer may have quit already
        let _ = self.payload_ch.send(None).await;
        // Wait until the `start` go-routine is done.
        self.done_ch.cancelled().await;
        Ok(())
    }

pub(crate) async fn finish_with_error(&self, error_code: &str, error_message: &str) -> Result<()> {
        let message = new_error_message(error_code.as_bytes(), error_message.as_bytes());
        tokio::select! {
            biased;
            _ = self.done_ch.cancelled() => {
                Err(anyhow!("messageWriter is done"))
            }
            _r = self.err_ch.send(message) => {
                // Wait until the `start` go-routine is done.
                self.done_ch.cancelled().await;
                Ok(())
            }
        }
    }
}
