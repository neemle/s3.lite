//! Behaviour of the S2 compress stream that feeds compressed PUTs (`newS2CompressStream` / `newS2CompressReader`): the
//! round trip through the S2 reader, the index of large inputs, the client that sends fewer bytes than announced, a
//! failing source, and closing the stream before its end.
#![allow(non_snake_case)]
use s3lite_gostd::vendor::io::ReadCloser as _;
use s3lite_gostd::vendor::s2;
use s3lite_services::cmd::*;
use s3lite_types::cmd::IncompleteBody;
use std::io::Cursor;
use tokio::io::{AsyncRead, AsyncReadExt};

fn text(n: usize) -> Vec<u8> {
    (0..n).map(|i| b"the quick brown fox "[i % 20] ^ ((i / 1000) % 3) as u8).collect()
}

fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x2545F4914F6CDD1Du64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

async fn decompress(stream: Vec<u8>) -> Vec<u8> {
    let mut r = s2::NewReader(Cursor::new(stream), Vec::new());
    s3lite_rt::io::read_all(&mut r).await.expect("a valid S2 stream")
}

async fn compress(data: &[u8], on: i64, encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let mut s = newS2CompressStream(Box::new(Cursor::new(data.to_vec())), on, encrypted);
    let out = s3lite_rt::io::read_all(&mut s.reader).await.expect("compressed bytes");
    let idx = (s.index)();
    (out, idx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn round_trip_of_text_noise_and_empty_input() {
    for data in [text(100_000), noise(70_000), Vec::new(), b"x".to_vec(), text(1 << 20)] {
        let (out, _) = compress(&data, data.len() as i64, false).await;
        assert_eq!(decompress(out).await, data, "{} bytes", data.len());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encrypted_streams_are_padded_and_still_round_trip() {
    let data = text(50_000);
    let (plain, _) = compress(&data, -1, false).await;
    let (padded, _) = compress(&data, -1, true).await;
    assert_eq!(padded.len() % 256, 0, "padded to compPadEncrypted");
    assert!(padded.len() >= plain.len());
    assert_eq!(decompress(padded).await, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_inputs_get_an_index_and_small_ones_do_not() {
    let (_, small) = compress(&text(1 << 20), -1, false).await;
    assert!(small.is_empty(), "no index below compMinIndexSize");
    let big = text((compMinIndexSize as usize) + (1 << 20));
    let (out, idx) = compress(&big, big.len() as i64, false).await;
    assert!(!idx.is_empty(), "an index above compMinIndexSize");
    assert_eq!(decompress(out).await.len(), big.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fewer_bytes_than_announced_fail_the_stream_with_incomplete_body() {
    let data = text(10_000);
    let mut s = newS2CompressStream(Box::new(Cursor::new(data)), 20_000, false);
    let mut sink = Vec::new();
    let err = s.reader.read_to_end(&mut sink).await.expect_err("the stream fails at its end");
    let err = anyhow::Error::from(err);
    assert!(s3lite_errkit::find::<_, IncompleteBody>(&err).is_some(), "{err:?}");
}

struct Failing(Cursor<Vec<u8>>);

impl AsyncRead for Failing {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let r = std::pin::Pin::new(&mut self.0).poll_read(cx, buf);
        if buf.filled().len() == before {
            return std::task::Poll::Ready(Err(std::io::Error::other("client went away")));
        }
        r
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_source_fails_the_stream_with_its_error() {
    let mut s = newS2CompressStream(Box::new(Failing(Cursor::new(text(5_000)))), -1, false);
    let mut sink = Vec::new();
    let err = s.reader.read_to_end(&mut sink).await.expect_err("the source error arrives");
    assert!(err.to_string().contains("client went away"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_blocking_read_closer_reads_everything_and_close_ends_an_open_stream() {
    let data = text(300_000);
    let (rc, _idx) = newS2CompressReader(Box::new(Cursor::new(data.clone())), data.len() as i64, false);
    let out = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 8192];
        loop {
            match rc.Read(&mut buf).unwrap() {
                0 => return out,
                n => out.extend_from_slice(&buf[..n]),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(decompress(out).await, data);

    // an endless source: Close releases the compressor, the next read fails instead of hanging
    let (rc, _) = newS2CompressReader(Box::new(tokio::io::repeat(7)), -1, false);
    let res = tokio::task::spawn_blocking(move || {
        let mut buf = vec![0u8; 4096];
        assert!(rc.Read(&mut buf).unwrap() > 0);
        rc.Close().unwrap();
        rc.Read(&mut buf)
    })
    .await
    .unwrap();
    assert!(res.is_err(), "reading a closed stream fails");
}
