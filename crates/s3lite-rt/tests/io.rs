//! Behaviour of the `tokio::io` adapters and the pipe of `s3lite_rt::io`.
use s3lite_rt::io::{copy_n, pipe, spawn_pipe, BlockOnRead, BlockingWrite};
use std::io;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A blocking std sink that records every write and can be told to fail.
#[derive(Default)]
struct Rec {
    got: Vec<u8>,
    chunk: usize,
    fail_after: Option<usize>,
}

impl io::Write for Rec {
    fn write(&mut self, p: &[u8]) -> io::Result<usize> {
        if self.fail_after.is_some_and(|n| self.got.len() >= n) {
            return Err(io::Error::other("sink failed"));
        }
        let n = if self.chunk == 0 { p.len() } else { p.len().min(self.chunk) };
        self.got.extend_from_slice(&p[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn blocking_write_forwards_every_byte_even_with_short_writes() {
    let mut w = BlockingWrite(Rec { chunk: 3, ..Default::default() });
    w.write_all(b"hello world").await.unwrap();
    w.flush().await.unwrap();
    assert_eq!(w.0.got, b"hello world");
}

#[tokio::test]
async fn blocking_write_reports_the_sink_error() {
    let mut w = BlockingWrite(Rec { fail_after: Some(2), chunk: 2, ..Default::default() });
    let error = w.write_all(b"abcdef").await.unwrap_err();
    assert_eq!(error.to_string(), "sink failed");
    assert_eq!(w.0.got, b"ab");
}

#[tokio::test]
async fn copy_n_copies_exactly_n_and_leaves_the_rest() {
    let mut source = io::Cursor::new(b"0123456789".to_vec());
    let mut out = Vec::new();
    let (n, res) = copy_n(&mut out, &mut source, 4).await;
    assert_eq!((n, res.unwrap()), (4, true));
    assert_eq!(out, b"0123");
    let mut rest = Vec::new();
    source.read_to_end(&mut rest).await.unwrap();
    assert_eq!(rest, b"456789");
}

#[tokio::test]
async fn copy_n_reports_a_source_that_ends_early() {
    let mut source = io::Cursor::new(b"abc".to_vec());
    let mut out = Vec::new();
    let (n, res) = copy_n(&mut out, &mut source, 10).await;
    assert_eq!((n, res.unwrap()), (3, false));
    assert_eq!(out, b"abc");
}

/// A reader that serves `data`, then fails.
struct Failing(io::Cursor<Vec<u8>>);

impl tokio::io::AsyncRead for Failing {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let r = std::pin::Pin::new(&mut self.0).poll_read(cx, buffer);
        if buffer.filled().len() == before {
            return std::task::Poll::Ready(Err(io::Error::other("source failed")));
        }
        r
    }
}

#[tokio::test]
async fn copy_n_reports_the_read_error_with_the_count_so_far() {
    let mut source = Failing(io::Cursor::new(b"xy".to_vec()));
    let mut out = Vec::new();
    let (n, res) = copy_n(&mut out, &mut source, 5).await;
    assert_eq!(n, 2);
    assert_eq!(res.unwrap_err().to_string(), "source failed");
    assert_eq!(out, b"xy");
}

#[tokio::test]
async fn pipe_carries_data_then_a_clean_end() {
    let (mut r, mut w) = pipe(2);
    let t = tokio::spawn(async move {
        for i in 0..50u8 {
            w.write_all(&[i; 100]).await.unwrap();
        }
        w.finish(None).await;
    });
    let mut got = Vec::new();
    r.read_to_end(&mut got).await.unwrap();
    t.await.unwrap();
    assert_eq!(got.len(), 5000);
    assert!(got.chunks(100).enumerate().all(|(i, c)| c.iter().all(|b| *b == i as u8)));
}

#[tokio::test]
async fn pipe_delivers_the_writer_error_after_the_data() {
    let (mut r, mut w) = pipe(4);
    w.write_all(b"partial").await.unwrap();
    w.finish(Some(io::Error::other("decode failed"))).await;
    let mut got = Vec::new();
    let mut head = [0u8; 7];
    r.read_exact(&mut head).await.unwrap();
    got.extend_from_slice(&head);
    let err = r.read_to_end(&mut got).await.unwrap_err();
    assert_eq!(err.to_string(), "decode failed");
    assert_eq!(got, b"partial", "the data written before the failure is delivered first");
}

#[tokio::test]
async fn pipe_write_fails_once_the_reader_is_dropped() {
    let (r, mut w) = pipe(1);
    drop(r);
    let error = w.write_all(b"data").await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}

#[tokio::test]
async fn pipe_back_pressure_blocks_the_writer_until_the_reader_reads() {
    let (mut r, mut w) = pipe(1);
    w.write_all(b"one").await.unwrap();
    let t = tokio::spawn(async move {
        w.write_all(b"two").await.unwrap();
        w.write_all(b"three").await.unwrap();
        w.finish(None).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!t.is_finished(), "the third chunk cannot be accepted before something was read");
    let mut got = Vec::new();
    r.read_to_end(&mut got).await.unwrap();
    t.await.unwrap();
    assert_eq!(got, b"onetwothree");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_handle_closes_a_blocked_writer_and_waits_for_it() {
    let (r, mut w) = pipe(1);
    let h = r.handle();
    let t = tokio::spawn(async move {
        let mut n = 0;
        while w.write_all(&[1u8; 64]).await.is_ok() {
            n += 1;
        }
        n
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    tokio::task::spawn_blocking(move || h.close_and_wait()).await.unwrap();
    assert!(t.is_finished() || t.await.unwrap() >= 1);
    drop(r);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_through_the_handle_wakes_a_reader_that_waits() {
    let (mut r, w) = pipe(1);
    let h = r.handle();
    let t = tokio::spawn(async move {
        let mut b = [0u8; 8];
        r.read(&mut b).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    h.close();
    let res = tokio::time::timeout(std::time::Duration::from_secs(5), t).await.expect("the reader was woken").unwrap();
    assert_eq!(res.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    drop(w);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocking_reader_drains_a_pipe_that_a_task_fills() {
    let (r, mut w) = pipe(2);
    let reader = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        io::Read::read_to_end(&mut BlockOnRead(r), &mut out).map(|_| out)
    });
    // far more than the channel holds: the writer waits for the blocking reader
    let payload: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    for chunk in payload.chunks(60_000) {
        w.write_all(chunk).await.unwrap();
    }
    w.finish(None).await;
    assert_eq!(reader.await.unwrap().unwrap(), payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocking_reader_sees_the_writer_error_after_the_data() {
    let (r, mut w) = pipe(4);
    w.write_all(b"abc").await.unwrap();
    w.finish(Some(io::Error::other("walk failed"))).await;
    let res = tokio::task::spawn_blocking(move || {
        let mut r = BlockOnRead(r);
        let mut buffer = [0u8; 8];
        let n = io::Read::read(&mut r, &mut buffer).unwrap();
        (buffer[..n].to_vec(), io::Read::read(&mut r, &mut buffer))
    })
    .await
    .unwrap();
    assert_eq!(res.0, b"abc");
    assert!(res.1.unwrap_err().to_string().contains("walk failed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spawn_pipe_ends_the_stream_with_the_result_of_the_producer() {
    let (mut ok, _h) = spawn_pipe(2, |w| {
        Box::pin(async move {
            w.write_all(b"all of it").await?;
            Ok(())
        })
    });
    let mut got = Vec::new();
    ok.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"all of it");

    let (mut bad, _h) = spawn_pipe(2, |w| {
        Box::pin(async move {
            w.write_all(b"half").await?;
            Err(io::Error::other("decode failed"))
        })
    });
    let mut got = Vec::new();
    let err = bad.read_to_end(&mut got).await.unwrap_err();
    assert_eq!(err.to_string(), "decode failed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_and_wait_returns_only_after_the_producer_stopped() {
    let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stopped.clone();
    let (mut r, h) = spawn_pipe(1, move |w| {
        Box::pin(async move {
            let res = loop {
                if let Err(e) = w.write_all(&[9u8; 1024]).await {
                    break Err(e);
                }
            };
            tokio::time::sleep(std::time::Duration::from_millis(100)).await; // cleanup after the failed write
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            res
        })
    });
    let mut first = [0u8; 16];
    r.read_exact(&mut first).await.unwrap();
    tokio::task::spawn_blocking(move || h.close_and_wait()).await.unwrap();
    assert!(stopped.load(std::sync::atomic::Ordering::SeqCst), "the producer finished before close_and_wait returned");
}
