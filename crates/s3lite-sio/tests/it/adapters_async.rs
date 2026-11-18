//! tokio `AsyncRead` / `AsyncWrite` adapters, including pending polls and failing peers.
use crate::common::*;
use s3lite_sio::*;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

/// Async source that returns `Pending` before every ready read, serves `step` bytes at a time and can
/// finish with an error.
struct Trickle {
    data: Vec<u8>,
    pos: usize,
    step: usize,
    pending_next: bool,
    fail_at_end: bool,
}

impl Trickle {
    fn new(data: Vec<u8>, step: usize) -> Self {
        Trickle { data, pos: 0, step, pending_next: true, fail_at_end: false }
    }
}

impl AsyncRead for Trickle {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        self.pending_next = !self.pending_next;
        if !self.pending_next {
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        if self.pos >= self.data.len() && self.fail_at_end {
            return Poll::Ready(Err(std::io::Error::other("boom")));
        }
        let n = self.step.min(self.data.len() - self.pos).min(buffer.remaining());
        buffer.put_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Poll::Ready(Ok(()))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Slow,
    FailWrite,
    ZeroWrite,
    FailFlush,
    FailShutdown,
}

/// Async sink that is `Pending` on every other call and takes at most `max` bytes per write.
struct SlowSink {
    out: Vec<u8>,
    max: usize,
    mode: Mode,
    toggle: bool,
    shut: bool,
}

impl SlowSink {
    fn new(mode: Mode, max: usize) -> Self {
        SlowSink { out: Vec::new(), max, mode, toggle: false, shut: false }
    }

    fn pend(&mut self, cx: &mut Context<'_>) -> bool {
        self.toggle = !self.toggle;
        if self.toggle {
            cx.waker().wake_by_ref();
        }
        self.toggle
    }
}

fn other(message: &str) -> std::io::Error {
    std::io::Error::other(message.to_string())
}

impl AsyncWrite for SlowSink {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.mode {
            Mode::FailWrite => return Poll::Ready(Err(other("disk full"))),
            Mode::ZeroWrite => return Poll::Ready(Ok(0)),
            _ => {}
        }
        if self.pend(cx) {
            return Poll::Pending;
        }
        let n = buffer.len().min(self.max);
        self.out.extend_from_slice(&buffer[..n]);
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.mode == Mode::FailFlush {
            return Poll::Ready(Err(other("flush failed")));
        }
        if self.pend(cx) {
            return Poll::Pending;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.shut = true;
        if self.mode == Mode::FailShutdown {
            return Poll::Ready(Err(other("shutdown failed")));
        }
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn async_readers_round_trip_through_every_output_type() {
    let plain = data(150000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    let mut enc: Box<dyn AsyncRead + Send + Unpin> = encrypt_reader(Trickle::new(plain.clone(), 8192), cfg(V20, AES_GCM)).unwrap();
    let mut got = Vec::new();
    enc.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, ct);
    let mut dec: DareReader<Trickle> = decrypt_reader(Trickle::new(ct, 8192), open_cfg()).unwrap();
    let mut got = Vec::new();
    dec.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, plain);
}

#[tokio::test]
async fn async_readers_survive_pending_and_tiny_reads() {
    let plain = data(70000);
    let ct = seal(cfg(V20, CHACHA20_POLY1305), &plain);
    let source = Trickle::new(ct, 1000);
    let mut dec: DareReader<Trickle> = decrypt_reader(source, open_cfg()).unwrap();
    let mut got = Vec::new();
    let mut buffer = [0u8; 333];
    loop {
        match dec.read(&mut buffer).await.unwrap() {
            0 => break,
            n => got.extend_from_slice(&buffer[..n]),
        }
    }
    assert_eq!(got, plain);
    let mut enc: DareReader<Trickle> = encrypt_reader(Trickle::new(plain, 4096), cfg(V20, CHACHA20_POLY1305)).unwrap();
    let mut got = Vec::new();
    enc.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, seal(cfg(V20, CHACHA20_POLY1305), &data(70000)));
}

#[tokio::test]
async fn async_reader_errors_are_reported_and_sticky() {
    let mut source = Trickle::new(data(10), 100);
    source.fail_at_end = true;
    let mut enc: DareReader<Trickle> = encrypt_reader(source, cfg(V20, AES_GCM)).unwrap();
    let e = enc.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!(e.to_string(), "boom");

    let mut bad = seal(cfg(V20, AES_GCM), &data(100));
    bad[20] ^= 1;
    let mut dec: DareReader<Trickle> = decrypt_reader(Trickle::new(bad.clone(), 64), open_cfg()).unwrap();
    for _ in 0..2 {
        let e = dec.read(&mut [0u8; 16]).await.unwrap_err();
        assert_eq!(io_root(&e), NOT_AUTHENTIC);
    }
    let cut = seal(cfg(V20, AES_GCM), &data(100));
    let mut dec: DareReader<Trickle> = decrypt_reader(Trickle::new(cut[..40].to_vec(), 64), open_cfg()).unwrap();
    let e = dec.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
    assert_eq!(dec.read(&mut [0u8; 4]).await.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn async_reader_returns_eof_repeatedly_after_the_end() {
    let mut r: DareReader<Trickle> = encrypt_reader(Trickle::new(Vec::new(), 1), open_cfg()).unwrap();
    assert_eq!(r.read(&mut [0u8; 8]).await.unwrap(), 0);
    assert_eq!(r.read(&mut [0u8; 8]).await.unwrap(), 0);
}

#[tokio::test]
async fn async_writers_match_the_one_shot_output() {
    let plain = data(150000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::Slow, 4096), cfg(V20, AES_GCM)).unwrap();
    for chunk in plain.chunks(9999) {
        w.write_all(chunk).await.unwrap();
    }
    w.flush().await.unwrap();
    w.shutdown().await.unwrap();
    assert_eq!(w.into_inner().out, ct);

    let mut d: Box<dyn AsyncWrite + Send + Unpin> = decrypt_writer(SlowSink::new(Mode::Slow, 4096), open_cfg()).unwrap();
    d.write_all(&ct).await.unwrap();
    d.shutdown().await.unwrap();
}

#[tokio::test]
async fn async_writers_handle_pending_and_partial_destinations() {
    let plain = data(70000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::Slow, 5000), cfg(V20, AES_GCM)).unwrap();
    for part in plain.chunks(40000) {
        w.write_all(part).await.unwrap(); // the second call has to drain the first package through a pending sink
    }
    w.flush().await.unwrap();
    w.shutdown().await.unwrap();
    let sink = w.into_inner();
    assert!(sink.shut, "shutdown reaches the destination");
    assert_eq!(sink.out, ct);

    let mut d: DareWriter<SlowSink> = decrypt_writer(SlowSink::new(Mode::Slow, 777), open_cfg()).unwrap();
    d.write_all(&ct).await.unwrap();
    d.shutdown().await.unwrap();
    assert_eq!(d.into_inner().out, plain);
}

#[tokio::test]
async fn async_writer_destination_failures_are_reported() {
    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::FailWrite, 10), cfg(V20, AES_GCM)).unwrap();
    w.write_all(b"buffered").await.unwrap();
    w.flush().await.unwrap(); // nothing is sealed yet, so there is nothing to drain
    assert_eq!(w.shutdown().await.unwrap_err().to_string(), "disk full");

    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::ZeroWrite, 10), cfg(V20, AES_GCM)).unwrap();
    w.write_all(b"buffered").await.unwrap();
    let e = w.shutdown().await.unwrap_err();
    assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::WriteZero, "failed to write"));

    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::FailFlush, 1000), cfg(V20, AES_GCM)).unwrap();
    assert_eq!(w.flush().await.unwrap_err().to_string(), "flush failed");

    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::FailShutdown, 1000), cfg(V20, AES_GCM)).unwrap();
    assert_eq!(w.shutdown().await.unwrap_err().to_string(), "shutdown failed");
}

#[tokio::test]
async fn a_failing_destination_is_reported_by_a_following_write() {
    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::FailWrite, 10), cfg(V20, AES_GCM)).unwrap();
    // 70000 bytes seal a full package immediately; the next write has to drain it first
    w.write_all(&data(70000)).await.unwrap();
    let e = w.write_all(b"more").await.unwrap_err();
    assert_eq!(e.to_string(), "disk full");
}

#[tokio::test]
async fn async_writer_rejects_writes_after_shutdown_and_bad_input() {
    let mut w: DareWriter<SlowSink> = encrypt_writer(SlowSink::new(Mode::Slow, 4096), cfg(V20, AES_GCM)).unwrap();
    w.shutdown().await.unwrap();
    let e = w.write(b"late").await.unwrap_err();
    assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::Other, "sio: write on closed writer"));

    let ct = seal(cfg(V20, AES_GCM), &data(100));
    let mut bad = ct.clone();
    bad[20] ^= 1;
    let mut d: DareWriter<SlowSink> = decrypt_writer(SlowSink::new(Mode::Slow, 4096), open_cfg()).unwrap();
    let e = d.write(&bad).await.unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::InvalidData, NOT_AUTHENTIC));

    let mut d: DareWriter<SlowSink> = decrypt_writer(SlowSink::new(Mode::Slow, 4096), open_cfg()).unwrap();
    d.write_all(&ct[..50]).await.unwrap();
    let e = d.shutdown().await.unwrap_err();
    assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
}
