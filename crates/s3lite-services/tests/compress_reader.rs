//! Behaviour of the S2 compress stream that feeds compressed PUTs (`newS2CompressStream` / `newS2CompressReader`): the
//! round trip through the S2 reader, the index of large inputs, the client that sends fewer bytes than announced, a
//! failing source, and closing the stream before its end.
use s3lite_s2 as s2;
use anyhow::anyhow;
use s3lite_erasure::cmd::ReadAt;
use s3lite_object_support::{COMP_MIN_INDEX_SIZE, new_s2_compress_reader, new_s2_compress_stream};
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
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
    let mut reader = s2::new_reader(Cursor::new(stream), Vec::new());
    s3lite_rt::io::read_all(&mut reader).await.expect("a valid S2 stream")
}

async fn compress(data: &[u8], on: i64, encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let mut s2_compress_stream = new_s2_compress_stream(Box::new(Cursor::new(data.to_vec())), on, encrypted);
    let out = s3lite_rt::io::read_all(&mut s2_compress_stream.reader).await.expect("compressed bytes");
    let idx = (s2_compress_stream.index)();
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
    let big = text((COMP_MIN_INDEX_SIZE as usize) + (1 << 20));
    let (out, index) = compress(&big, big.len() as i64, false).await;
    assert!(!index.is_empty(), "an index above compMinIndexSize");
    assert_eq!(decompress(out).await.len(), big.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fewer_bytes_than_announced_fail_the_stream_with_incomplete_body() {
    let data = text(10_000);
    let mut s2_compress_stream = new_s2_compress_stream(Box::new(Cursor::new(data)), 20_000, false);
    let mut sink = Vec::new();
    let err = s2_compress_stream.reader.read_to_end(&mut sink).await.expect_err("the stream fails at its end");
    let err = anyhow::Error::from(err);
    assert!(s3lite_errkit::find::<_, IncompleteBody>(&err).is_some(), "{err:?}");
}

struct Failing(Cursor<Vec<u8>>);

impl AsyncRead for Failing {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let test_poll_read = std::pin::Pin::new(&mut self.0).poll_read(cx, buffer);
        if buffer.filled().len() == before {
            return std::task::Poll::Ready(Err(std::io::Error::other("client went away")));
        }
        test_poll_read
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_source_fails_the_stream_with_its_error() {
    let mut s2_compress_stream = new_s2_compress_stream(Box::new(Failing(Cursor::new(text(5_000)))), -1, false);
    let mut sink = Vec::new();
    let error = s2_compress_stream.reader.read_to_end(&mut sink).await.expect_err("the source error arrives");
    assert!(error.to_string().contains("client went away"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_blocking_read_closer_reads_everything_and_close_ends_an_open_stream() {
    let data = text(300_000);
    let (rc, _idx) = new_s2_compress_reader(Box::new(Cursor::new(data.clone())), data.len() as i64, false);
    let out = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let mut buffer = vec![0u8; 8192];
        loop {
            match rc.read_into(&mut buffer).unwrap() {
                0 => return out,
                n => out.extend_from_slice(&buffer[..n]),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(decompress(out).await, data);

    // an endless source: Close releases the compressor, the next read fails instead of hanging
    let (rc, _) = new_s2_compress_reader(Box::new(tokio::io::repeat(7)), -1, false);
    let res = tokio::task::spawn_blocking(move || {
        let mut buffer = vec![0u8; 4096];
        assert!(rc.read_into(&mut buffer).unwrap() > 0);
        rc.close().unwrap();
        rc.read_into(&mut buffer)
    })
    .await
    .unwrap();
    assert!(res.is_err(), "reading a closed stream fails");
}
