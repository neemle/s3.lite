//! tokio `AsyncRead` / `AsyncWrite` adapters, including pending polls and failing peers.
use crate::common::{Mode, SlowSink, V20, cfg, data, decrypting, io_root, open_cfg, seal};
use s3lite_sio::{
    AES_GCM, CHACHA20_POLY1305, DareReader, ERR_UNEXPECTED_EOF, NOT_AUTHENTIC, decrypt_reader,
    encrypt_reader,
};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf};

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
    let error = enc.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!(error.to_string(), "boom");

    let mut bad = seal(cfg(V20, AES_GCM), &data(100));
    bad[20] ^= 1;
    let mut dec: DareReader<Trickle> = decrypt_reader(Trickle::new(bad.clone(), 64), open_cfg()).unwrap();
    for _ in 0..2 {
        let error = dec.read(&mut [0u8; 16]).await.unwrap_err();
        assert_eq!(io_root(&error), NOT_AUTHENTIC);
    }
    let cut = seal(cfg(V20, AES_GCM), &data(100));
    let mut dec: DareReader<Trickle> = decrypt_reader(Trickle::new(cut[..40].to_vec(), 64), open_cfg()).unwrap();
    let error = dec.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!((error.kind(), io_root(&error)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
    assert_eq!(dec.read(&mut [0u8; 4]).await.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn async_reader_returns_eof_repeatedly_after_the_end() {
    let mut test_encrypt_reader: DareReader<Trickle> = encrypt_reader(Trickle::new(Vec::new(), 1), open_cfg()).unwrap();
    assert_eq!(test_encrypt_reader.read(&mut [0u8; 8]).await.unwrap(), 0);
    assert_eq!(test_encrypt_reader.read(&mut [0u8; 8]).await.unwrap(), 0);
}

#[tokio::test]
async fn async_decrypt_writers_release_the_plaintext_through_pending_and_partial_sinks() {
    let plain = data(150000);
    let ct = seal(cfg(V20, AES_GCM), &plain);
    for max in [4096, 777, 5000] {
        let (sink, out, shut) = SlowSink::new(Mode::Slow, max);
        let mut writer = decrypting(sink);
        for piece in ct.chunks(40000) {
            writer.write_all(piece).await.unwrap(); // the next call has to drain the previous package through a pending sink
        }
        writer.flush().await.unwrap();
        writer.shutdown().await.unwrap();
        assert!(shut.load(Ordering::SeqCst), "shutdown reaches the destination");
        assert_eq!(*out.lock().unwrap(), plain, "max {max}");
    }
}

#[tokio::test]
async fn async_writer_destination_failures_are_reported() {
    let ct = seal(cfg(V20, AES_GCM), &data(100));
    for (mode, error) in [(Mode::FailWrite, "disk full"), (Mode::FailShutdown, "shutdown failed")] {
        let (sink, _, _) = SlowSink::new(mode, 10);
        let mut writer = decrypting(sink);
        writer.write_all(&ct).await.unwrap(); // decrypted into the writer, not yet drained
        assert_eq!(writer.shutdown().await.unwrap_err().to_string(), error);
    }

    let (sink, _, _) = SlowSink::new(Mode::FailWrite, 10);
    let mut writer = decrypting(sink);
    writer.flush().await.unwrap(); // nothing is decrypted yet, so there is nothing to drain
    writer.write_all(&ct).await.unwrap();
    assert_eq!(writer.flush().await.unwrap_err().to_string(), "disk full");

    let (sink, _, _) = SlowSink::new(Mode::ZeroWrite, 10);
    let mut writer = decrypting(sink);
    writer.write_all(&ct).await.unwrap();
    let test_error = writer.shutdown().await.unwrap_err();
    assert_eq!((test_error.kind(), test_error.to_string().as_str()), (std::io::ErrorKind::WriteZero, "failed to write"));

    let (sink, _, _) = SlowSink::new(Mode::FailFlush, 1000);
    assert_eq!(decrypting(sink).flush().await.unwrap_err().to_string(), "flush failed");
}

#[tokio::test]
async fn a_failing_destination_is_reported_by_a_following_write() {
    let (sink, _, _) = SlowSink::new(Mode::FailWrite, 10);
    let mut writer = decrypting(sink);
    // the first package decrypts to 65536 bytes at once; the next write has to drain them first
    writer.write_all(&seal(cfg(V20, AES_GCM), &data(70000))).await.unwrap();
    let error = writer.write_all(b"more").await.unwrap_err();
    assert_eq!(error.to_string(), "disk full");
}

#[tokio::test]
async fn async_writer_rejects_writes_after_shutdown_and_bad_input() {
    let (sink, _, _) = SlowSink::new(Mode::Slow, 4096);
    let mut writer = decrypting(sink);
    writer.shutdown().await.unwrap();
    let error = writer.write(b"late").await.unwrap_err();
    assert_eq!((error.kind(), error.to_string().as_str()), (std::io::ErrorKind::Other, "sio: write on closed writer"));

    let ct = seal(cfg(V20, AES_GCM), &data(100));
    let mut bad = ct.clone();
    bad[20] ^= 1;
    let (sink, _, _) = SlowSink::new(Mode::Slow, 4096);
    let mut rejecting = decrypting(sink);
    let error = rejecting.write(&bad).await.unwrap_err();
    assert_eq!((error.kind(), io_root(&error)), (std::io::ErrorKind::InvalidData, NOT_AUTHENTIC));
    let error = rejecting.shutdown().await.unwrap_err();
    assert_eq!(io_root(&error), NOT_AUTHENTIC, "shutdown after a rejected write reports the same error");

    let (sink, _, _) = SlowSink::new(Mode::Slow, 4096);
    let mut truncated = decrypting(sink);
    truncated.write_all(&ct[..50]).await.unwrap();
    let error = truncated.shutdown().await.unwrap_err();
    assert_eq!((error.kind(), io_root(&error)), (std::io::ErrorKind::UnexpectedEof, ERR_UNEXPECTED_EOF));
}
