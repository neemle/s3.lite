//! The in-process byte pipe.
use crate::io::{pipe, spawn_pipe, PipeHandle, PipeReader, PipeWriter};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What a [`spawn_scripted`] producer does: writes `payload`, then either fails with `error` or, with `endless`, keeps
/// writing until the reader is gone; `stopped` is raised once it has stopped touching the pipe.
struct Plan {
    payload: &'static [u8],
    error: Option<&'static str>,
    endless: bool,
    stopped: Arc<AtomicBool>,
}

/// The producer of a plan: writes the payload, then ends as the plan says.
async fn produce(writer: &mut PipeWriter, plan: Plan) -> io::Result<()> {
    writer.write_all(plan.payload).await?;
    let result = if plan.endless { write_until_closed(writer).await } else { plan.error.map_or(Ok(()), |message| Err(io::Error::other(message))) };
    plan.stopped.store(true, Ordering::SeqCst);
    result
}

async fn write_until_closed(writer: &mut PipeWriter) -> io::Result<()> {
    loop {
        writer.write_all(&[9u8; 1024]).await?;
    }
}

/// The one producer closure type every `spawn_pipe` test goes through.
fn spawn_scripted(chunks: usize, plan: Plan) -> (PipeReader, PipeHandle) {
    spawn_pipe(chunks, move |writer| Box::pin(produce(writer, plan)))
}

fn plan(payload: &'static [u8], error: Option<&'static str>, endless: bool) -> Plan {
    Plan { payload, error, endless, stopped: Arc::new(AtomicBool::new(false)) }
}

#[tokio::test]
async fn data_arrives_in_order_and_then_a_clean_end() {
    let (mut reader, mut writer) = pipe(2);
    let producer = tokio::spawn(async move {
        for index in 0..50u8 {
            writer.write_all(&[index; 100]).await.expect("reader alive");
        }
        writer.flush().await.expect("flush");
        writer.finish(None).await;
    });
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.expect("clean end");
    producer.await.expect("producer");
    assert_eq!(got.len(), 5000);
    assert!(got.chunks(100).enumerate().all(|(index, chunk)| chunk.iter().all(|byte| *byte == index as u8)));
}

#[tokio::test]
async fn the_writer_error_follows_the_data_written_before_it() {
    let (mut reader, mut writer) = pipe(4);
    writer.write_all(b"partial").await.expect("write");
    writer.finish(Some(io::Error::other("decode failed"))).await;
    let mut got = Vec::new();
    let error = reader.read_to_end(&mut got).await.expect_err("writer error");
    assert_eq!(error.to_string(), "decode failed");
    assert_eq!(got, b"partial");
}

#[tokio::test]
async fn an_empty_write_is_accepted_without_sending_anything() {
    let (mut reader, mut writer) = pipe(1);
    assert_eq!(writer.write(b"").await.expect("empty write"), 0);
    writer.finish(None).await;
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.expect("end");
    assert!(got.is_empty());
}

#[tokio::test]
async fn writing_fails_once_the_reader_is_dropped() {
    let (reader, mut writer) = pipe(1);
    drop(reader);
    let error = writer.write_all(b"data").await.expect_err("reader gone");
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}

#[tokio::test(start_paused = true)]
async fn back_pressure_holds_the_writer_until_the_reader_takes_a_chunk() {
    let (mut reader, mut writer) = pipe(1);
    writer.write_all(b"one").await.expect("first chunk fits");
    let blocked = tokio::time::timeout(Duration::from_secs(1), writer.write_all(b"two")).await;
    assert!(blocked.is_err(), "the second chunk cannot be accepted before something was read");
    let mut first = [0u8; 3];
    reader.read_exact(&mut first).await.expect("first chunk");
    assert_eq!(&first, b"one");
    writer.write_all(b"two").await.expect("room again");
    writer.finish(None).await;
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).await.expect("rest");
    assert_eq!(rest, b"two");
}

#[tokio::test]
async fn a_shut_down_writer_refuses_data_and_ends_the_stream_without_an_error() {
    let (mut reader, mut writer) = pipe(2);
    writer.write_all(b"last").await.expect("write");
    writer.shutdown().await.expect("shutdown");
    let error = writer.write_all(b"more").await.expect_err("closed");
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    writer.finish(Some(io::Error::other("lost: nobody to tell"))).await;
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.expect("clean end");
    assert_eq!(got, b"last");
}

#[tokio::test]
async fn a_finisher_ends_the_stream_while_something_else_owns_the_writer() {
    let (mut reader, mut writer) = pipe(4);
    let finisher = writer.finisher();
    writer.write_all(b"head").await.expect("write");
    drop(writer);
    finisher.finish(Some(io::Error::other("compressor failed"))).await;
    let mut got = Vec::new();
    let error = reader.read_to_end(&mut got).await.expect_err("finisher error");
    assert_eq!(error.to_string(), "compressor failed");
    assert_eq!(got, b"head");
}

#[tokio::test]
async fn closing_through_the_handle_wakes_a_reader_that_waits_and_fails_later_reads() {
    let (mut reader, writer) = pipe(1);
    let handle = reader.handle();
    let waiting = tokio::spawn(async move {
        let mut buffer = [0u8; 8];
        let first = reader.read(&mut buffer).await;
        let second = reader.read(&mut buffer).await;
        (first, second)
    });
    tokio::task::yield_now().await; // the reader polls the empty channel and parks
    handle.close();
    handle.close(); // nobody is waiting any more
    let (first, second) = waiting.await.expect("reader task");
    assert_eq!(first.expect_err("woken by the close").kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(second.expect_err("closed for good").kind(), io::ErrorKind::BrokenPipe);
    drop(writer);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_and_wait_returns_only_after_the_producer_stopped() {
    let stopped = Arc::new(AtomicBool::new(false));
    let (mut reader, handle) = spawn_scripted(1, Plan { stopped: stopped.clone(), ..plan(b"x", None, true) });
    let mut first = [0u8; 1];
    reader.read_exact(&mut first).await.expect("first byte");
    tokio::task::spawn_blocking(move || handle.close_and_wait()).await.expect("close_and_wait");
    assert!(stopped.load(Ordering::SeqCst), "the producer finished before close_and_wait returned");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_and_wait_returns_at_once_when_the_writer_is_already_gone() {
    let (reader, writer) = pipe(1);
    let handle = reader.handle();
    drop(writer);
    tokio::task::spawn_blocking(move || handle.close_and_wait()).await.expect("close_and_wait");
    drop(reader);
}

#[tokio::test]
async fn spawn_pipe_ends_the_stream_with_the_result_of_the_producer() {
    let (mut ok, _handle) = spawn_scripted(2, plan(b"all of it", None, false));
    let mut got = Vec::new();
    ok.read_to_end(&mut got).await.expect("clean end");
    assert_eq!(got, b"all of it");

    let (mut bad, _handle) = spawn_scripted(2, plan(b"half", Some("decode failed"), false));
    let mut got = Vec::new();
    let error = bad.read_to_end(&mut got).await.expect_err("producer error");
    assert_eq!(error.to_string(), "decode failed");
    assert_eq!(got, b"half");
}
