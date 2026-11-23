//! The message writer: what it writes and when (paused time), in which order, and what it does when the response goes away.

use crate::internal::s3select::message::constants::BUF_LENGTH;
use crate::internal::s3select::message::constants::CONTINUATION_MESSAGE;
use crate::internal::s3select::message::constants::END_MESSAGE;
use crate::internal::s3select::message::message_len::new_error_message;
use crate::internal::s3select::message::message_len::new_progress_message;
use crate::internal::s3select::message::message_len::new_records_message;
use crate::internal::s3select::message::message_len::new_stats_message;
use super::super::BUF_POOL;
use super::*;
use crate::internal::ResponseSink;
use std::sync::Arc;
use parking_lot::Mutex as PMutex;
use std::io::Write;
use std::sync::atomic::AtomicI64;
use std::time::Duration;

/// A response body everyone can look into; it fails every write after the first `allowed` ones.
#[derive(Clone)]
struct Sink {
    bytes: Arc<PMutex<Vec<u8>>>,
    writes_left: Arc<AtomicI64>,
}

impl Sink {
    fn unlimited() -> Sink {
        Sink { bytes: Arc::default(), writes_left: Arc::new(AtomicI64::new(i64::MAX)) }
    }

    fn failing_after(allowed: i64) -> Sink {
        Sink { bytes: Arc::default(), writes_left: Arc::new(AtomicI64::new(allowed)) }
    }

    fn written(&self) -> Vec<u8> {
        self.bytes.lock().clone()
    }
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.writes_left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) <= 0 {
            return Err(std::io::Error::other("the client is gone"));
        }
        self.bytes.lock().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn writer(sink: &Sink, progress: Option<Box<dyn ProgressSource>>) -> Arc<MessageWriter> {
    let response: ResponseSink = Box::new(sink.clone());
    new_message_writer(Arc::new(PMutex::new(response)), progress)
}

fn record(text: &[u8]) -> BytesBuffer {
    let mut buffer = BUF_POOL.get_value();
    buffer.reset();
    std::io::Write::write_all(&mut buffer, text).unwrap();
    buffer
}

fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).filter(|window| *window == needle).count()
}

/// The payloads of the Records messages of a stream, in order.
fn record_payloads(stream: &[u8]) -> Vec<Vec<u8>> {
    let mut payloads = Vec::new();
    let mut at = 0;
    while at + 12 <= stream.len() {
        let total = u32::from_be_bytes(stream[at..at + 4].try_into().unwrap()) as usize;
        let header = u32::from_be_bytes(stream[at + 4..at + 8].try_into().unwrap()) as usize;
        let message = &stream[at..at + total];
        if message[12..12 + header].ends_with(b"Records") {
            payloads.push(message[12 + header..total - 4].to_vec());
        }
        at += total;
    }
    payloads
}

#[tokio::test(start_paused = true)]
async fn an_idle_writer_keeps_the_response_alive() {
    let sink = Sink::unlimited();
    let writer = writer(&sink, None);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(occurrences(&sink.written(), CONTINUATION_MESSAGE), 2);
    writer.finish(0, 0).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn progress_is_reported_every_minute_when_it_was_asked_for() {
    let sink = Sink::unlimited();
    let writer = writer(&sink, Some(Box::new(|| (5, 4))));
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(occurrences(&sink.written(), &new_progress_message(5, 4, 0)), 1);
    writer.finish(5, 4).await.unwrap();
    let silent = Sink::unlimited();
    let writer = self::writer(&silent, None);
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(occurrences(&silent.written(), &new_progress_message(5, 4, 0)), 0);
    writer.finish(0, 0).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn records_wait_for_the_staging_tick_and_the_end_sends_the_statistics() {
    let sink = Sink::unlimited();
    let writer = writer(&sink, None);
    writer.send_record(record(b"a,b\n")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(occurrences(&sink.written(), &new_records_message(b"a,b\n")), 1);
    writer.send_record(record(b"c,d\n")).await.unwrap();
    writer.finish(10, 8).await.unwrap();
    let written = sink.written();
    assert!(written.ends_with(&[new_records_message(b"c,d\n"), new_stats_message(10, 8, 8), END_MESSAGE.to_vec()].concat()));
}

#[tokio::test(start_paused = true)]
async fn a_record_larger_than_a_message_is_split_without_losing_a_byte() {
    let sink = Sink::unlimited();
    let writer = writer(&sink, None);
    let data: Vec<u8> = (0..(*BUF_LENGTH * 2 + 100)).map(|index| (index % 251) as u8).collect();
    writer.send_record(record(&data)).await.unwrap();
    writer.finish(1, 1).await.unwrap();
    let payloads = record_payloads(&sink.written());
    assert_eq!(payloads.len(), 3);
    assert_eq!(payloads[0].len(), *BUF_LENGTH);
    assert_eq!(payloads.concat(), data);
}

#[tokio::test(start_paused = true)]
async fn an_error_follows_the_records_before_it_and_ends_the_stream() {
    let sink = Sink::unlimited();
    let writer = writer(&sink, None);
    writer.send_record(record(b"x\n")).await.unwrap();
    writer.finish_with_error("Boom", "it broke").await.unwrap();
    let written = sink.written();
    assert_eq!(written, [new_records_message(b"x\n"), new_error_message(b"Boom", b"it broke")].concat());
    // nothing goes on after the end
    assert!(writer.finish(0, 0).await.is_err());
    assert!(writer.send_record(record(b"late\n")).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_response_that_went_away_stops_the_writer() {
    for allowed in [0, 1] {
        let sink = Sink::failing_after(allowed);
        let writer = writer(&sink, None);
        let sent = writer.send_record(record(b"x\n")).await;
        assert!(sent.is_ok());
        // the keep-alive (nothing allowed) or the staged record (one write allowed) fails
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(writer.send_record(record(b"y\n")).await.is_err(), "{allowed}");
        assert!(writer.finish(0, 0).await.is_err());
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_buffer_that_cannot_be_written_stops_the_writer() {
    let sink = Sink::failing_after(0);
    let writer = writer(&sink, None);
    writer.send_record(record(&vec![b'z'; *BUF_LENGTH + 10])).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(writer.send_record(record(b"y\n")).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn the_end_is_not_sent_when_the_statistics_cannot_be_written() {
    // the records message is the first write, the statistics the second
    let sink = Sink::failing_after(1);
    let writer = writer(&sink, None);
    writer.send_record(record(b"x\n")).await.unwrap();
    writer.finish(1, 1).await.unwrap();
    assert_eq!(sink.written(), new_records_message(b"x\n"));
}

#[tokio::test(start_paused = true)]
async fn an_error_is_not_sent_when_the_records_before_it_cannot_be_written() {
    let sink = Sink::failing_after(0);
    let writer = writer(&sink, None);
    writer.send_record(record(b"x\n")).await.unwrap();
    writer.finish_with_error("Boom", "it broke").await.unwrap();
    assert!(sink.written().is_empty());
}

#[test]
fn a_buffer_reads_what_was_written_and_forgets_it_when_asked() {
    let mut buffer = BytesBuffer::with_capacity(16);
    buffer.write_string("hello world");
    assert_eq!(buffer.length(), 11);
    assert_eq!(buffer.next(6), b"hello ");
    assert_eq!(buffer.bytes(), b"world");
    assert_eq!(buffer.next(100), b"world");
    assert_eq!(buffer.length(), 0);
    buffer.reset();
    buffer.write_string("abc");
    buffer.truncate_to(2);
    assert_eq!(buffer.bytes(), b"ab");
    assert_eq!(std::io::Write::flush(&mut buffer).ok(), Some(()));
}

#[tokio::test(start_paused = true)]
async fn records_that_cannot_be_written_stop_the_writer_before_the_error_of_the_caller() {
    let sink = Sink::failing_after(0);
    let message_writer = writer(&sink, None);
    // the writer has not run yet: the records and the error wait for it together, the error is taken first
    let too_large = vec![b'x'; *BUF_LENGTH + 10];
    message_writer.send_record(record(&too_large)).await.unwrap();
    assert!(message_writer.finish_with_error("Code", "text").await.is_ok());
    assert!(sink.written().is_empty());
    assert!(message_writer.send_record(record(b"late")).await.is_err());
}
