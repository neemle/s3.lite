use s3lite_kernel::internal::ioutil::*;
use anyhow::anyhow;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::ioutil::reader_skip::tempdir;
use crate::ioutil::flaky::Flaky;
use crate::ioutil::short::Short;
use crate::ioutil::work_fn::WorkFn;

#[test]
fn copy_aligned_streams_unaligned_totals() {
    let directory = tempdir("ioutil_aligned");
    let file = std::fs::File::create(directory.join("sink")).unwrap();
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let mut out = Vec::new();
    let mut buffer = vec![0u8; 4096];
    let n = copy_aligned(&mut out, &mut Cursor::new(data.clone()), &mut buffer, data.len() as i64, &file).unwrap();
    assert_eq!(n, 10_000);
    assert!(out == data);
    // zero total is a no-op
    assert_eq!(copy_aligned(&mut Vec::new(), &mut Cursor::new(vec![1u8]), &mut buffer, 0, &file).unwrap(), 0);
    // exactly aligned
    let aligned = vec![7u8; 8192];
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(aligned.clone()), &mut buffer, 8192, &file).unwrap(), 8192);
    assert_eq!(out, aligned);
    // unknown size (total < 0) copies until EOF
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(data.clone()), &mut buffer, -1, &file).unwrap(), 10_000);
    assert!(out == data);
    // the source ends before the announced size
    let mut out = Vec::new();
    let error = copy_aligned(&mut out, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "unexpected EOF");
    // a source error is returned as is
    let error = copy_aligned(&mut Vec::new(), &mut Flaky { script: vec![Err(std::io::Error::other("src down"))] }, &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "src down");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn copy_aligned_reports_short_and_failed_writes() {
    let directory = tempdir("ioutil_aligned_err");
    let file = std::fs::File::create(directory.join("sink")).unwrap();
    let mut buffer = vec![0u8; 4096];
    let data = vec![1u8; 4096];
    // aligned write that is short
    let error = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(data.clone()), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(error.to_string(), "short write");
    // aligned write that fails
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(data), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // a buffer larger than one block: the aligned part and the unaligned tail are written separately
    let mut wide = vec![0u8; 8192];
    let big = vec![1u8; 5000];
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error", "aligned part fails");
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error", "tail fails");
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap(), 5000);
    assert_eq!(out, big);
    // a 4096-byte buffer: the second block is the unaligned tail
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // unaligned tail only (shorter than one block): the tail write fails
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // short tail write
    let error = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "short write");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn safe_close_drops_the_sender() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<u8>(1);
    safe_close(Some(sender));
    assert!(receiver.try_recv().is_err());
    assert!(matches!(receiver.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
    // closing "nil" only prints a stack, it must not panic
    safe_close::<u8>(None);
}

// ---- pipes ----

#[test]
fn io_pipe_is_synchronous_and_reports_eof_and_errors() {
    let (value, w) = io_pipe();
    let writer = std::thread::spawn(move || {
        assert_eq!(w.write_from(b"hello").unwrap(), 5);
        assert_eq!(w.write_from(b"").unwrap(), 0);
        w.close().unwrap();
        w
    });
    let mut got = Vec::new();
    let mut buffer = [0u8; 3];
    loop {
        let n = value.read_into(&mut buffer).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(got, b"hello");
    let w = writer.join().unwrap();
    // writing after the writer closed fails
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "io: read/write on closed pipe");
    assert_eq!(value.read_into(&mut buffer).unwrap(), 0, "still EOF");
}

#[test]
fn io_pipe_writer_close_with_error_surfaces_to_the_reader() {
    let (value, w) = io_pipe();
    w.close_with_error(Some(anyhow!("upstream failed"))).unwrap();
    w.close_with_error(Some(anyhow!("ignored second error"))).unwrap();
    let error = value.read_into(&mut [0u8; 4]).unwrap_err();
    assert_eq!(error.to_string(), "upstream failed");
}

#[test]
fn io_pipe_reader_close_breaks_the_writer() {
    let (value, w) = io_pipe();
    value.close().unwrap();
    let error = w.write_from(b"data").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "io: read/write on closed pipe");
    assert_eq!(value.read_into(&mut [0u8; 1]).unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    let (value, w) = io_pipe();
    value.close_with_error(Some(anyhow!("reader gone"))).unwrap();
    value.close_with_error(Some(anyhow!("second"))).unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "reader gone");
}

#[test]
fn io_pipe_reader_closing_unblocks_a_pending_writer() {
    let (value, w) = io_pipe();
    let writer = std::thread::spawn(move || w.write_from(b"blocked until read or closed"));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!writer.is_finished());
    value.close_with_error(Some(anyhow!("stop"))).unwrap();
    assert_eq!(writer.join().unwrap().unwrap_err().to_string(), "stop");
}

#[test]
fn io_pipe_second_write_waits_for_the_first_to_be_consumed() {
    let (value, w) = io_pipe();
    let w = Arc::new(w);
    let w1 = w.clone();
    let first = std::thread::spawn(move || w1.write_from(b"first"));
    std::thread::sleep(Duration::from_millis(40));
    let w2 = w;
    let second = std::thread::spawn(move || w2.write_from(b"second"));
    std::thread::sleep(Duration::from_millis(40));
    let mut buffer = [0u8; 16];
    let mut got = Vec::new();
    while got.len() < 11 {
        let n = value.read_into(&mut buffer).unwrap();
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(first.join().unwrap().unwrap(), 5);
    assert_eq!(second.join().unwrap().unwrap(), 6);
    assert_eq!(got.len(), 11);
    // io::Read / io::Write adapters
    let (mut value, w) = io_pipe();
    std::thread::spawn(move || {
        let mut w = w;
        w.write_all(b"via trait").unwrap();
        w.flush().unwrap();
    });
    let mut items = [0u8; 9];
    value.read_exact(&mut items).unwrap();
    assert_eq!(&items, b"via trait");
}

#[test]
fn wait_pipe_blocks_the_reader_close_until_the_writer_closed() {
    let (value, mut w) = wait_pipe();
    let reader = std::thread::spawn(move || {
        let mut value = value;
        let mut all = Vec::new();
        value.read_to_end(&mut all).unwrap();
        // CloseWithError waits for the writer side to finish
        value.close_with_error(None).unwrap();
        all
    });
    w.write_all(b"payload").unwrap();
    w.flush().unwrap();
    w.close_with_error(None).unwrap();
    w.close_with_error(None).unwrap(); // idempotent: `done` runs once
    assert_eq!(reader.join().unwrap(), b"payload");
}

#[test]
fn wait_pipe_reader_close_waits_for_the_writer() {
    let (value, w) = wait_pipe();
    let closer = std::thread::spawn(move || value.close_with_error(Some(anyhow!("reader done"))));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!closer.is_finished(), "waits for the writer side");
    // the writer notices the closed reader and releases the wait group
    assert!(w.write_from(b"x").is_err());
    w.close_with_error(None).unwrap();
    closer.join().unwrap().unwrap();
}

#[test]
fn sync_wait_group_stand_in() {
    let wg = SyncWaitGroup::default();
    wg.add_entry(2);
    let w = wg.clone();
    let waiter = std::thread::spawn(move || w.wait());
    std::thread::sleep(Duration::from_millis(30));
    assert!(!waiter.is_finished());
    wg.done();
    wg.done();
    waiter.join().unwrap();
    wg.wait(); // already zero
}

pub(super) fn work<Fut>(f: impl FnOnce(CancellationToken) -> Fut + Send + 'static) -> WorkFn
where
    Fut: std::future::Future<Output = anyhow::Result<u8>> + Send + 'static,
{
    Box::new(move |item| Box::pin(f(item)))
}

pub(super) async fn wd(ctx: CancellationToken, timeout: Duration, f: WorkFn) -> anyhow::Result<u8> {
    with_deadline(ctx, timeout, f).await
}

#[tokio::test]
async fn with_deadline_returns_the_value_the_error_or_the_timeout() {
    let value = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(42) })).await.unwrap();
    assert_eq!(value, 42);
    let entry = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Err(anyhow!("work failed")) })).await.unwrap_err();
    assert_eq!(entry.to_string(), "work failed");
    let entry = wd(
        CancellationToken::new(),
        Duration::from_millis(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context deadline exceeded");
}
