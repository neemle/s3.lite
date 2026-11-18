//! Contract of `s3lite-s2` through its public API only: block and stream round trips, the stream index, and rejection
//! of corrupt input. Byte-level expectations against the Go library live in `golden_s2.rs`.
use std::io::Read;
use std::sync::{Arc, Mutex};

use s3lite_rt::block_on;
use s3lite_s2 as s2;

/// A shared in-memory sink for the async writer.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl tokio::io::AsyncWrite for Sink {
    fn poll_write(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, p: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        self.0.lock().unwrap().extend_from_slice(p);
        std::task::Poll::Ready(Ok(p.len()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7) % 251) as u8 ^ (i / 1000) as u8).collect()
}

fn compress_stream(plain: &[u8], options: Vec<s2::WriterOption>) -> (Vec<u8>, Vec<u8>) {
    let sink = Sink::default();
    let mut w = s2::new_writer(sink.clone(), options);
    let index = block_on(async {
        w.write_from(plain).await.unwrap();
        let (index, res) = w.close_index().await;
        res.unwrap();
        index
    });
    let out = sink.0.lock().unwrap().clone();
    (out, index)
}

#[test]
fn a_block_round_trips_and_reports_its_decoded_length() {
    for n in [0usize, 1, 31, 32, 4096, 100_000] {
        let plain = sample(n);
        let enc = s2::encode_value(&plain);
        assert_eq!(s2::decoded_len(&enc).unwrap(), n);
        assert_eq!(s2::decode_value(&enc).unwrap(), plain, "n={n}");
    }
}

#[test]
fn compressible_input_gets_smaller() {
    let plain = vec![b'a'; 64 * 1024];
    assert!(s2::encode_value(&plain).len() < plain.len() / 10);
}

#[test]
fn a_stream_round_trips_through_the_sync_reader() {
    let plain = sample(300_000);
    let (stream, _) = compress_stream(&plain, vec![s2::writer_block_size(64 << 10)]);
    let mut back = Vec::new();
    s2::new_reader_sync(std::io::Cursor::new(stream)).read_to_end(&mut back).unwrap();
    assert_eq!(back, plain);
}

#[test]
fn the_stream_index_finds_the_block_that_holds_an_offset() {
    let plain = sample(400_000);
    let (_, index) = compress_stream(&plain, vec![s2::writer_block_size(64 << 10), s2::writer_add_index()]);
    let mut idx = s2::Index::default();
    idx.load(&index).unwrap();
    assert_eq!(idx.total_uncompressed, plain.len() as i64);
    let (compressed_off, uncompressed_off) = idx.find(200_000).unwrap();
    assert!(uncompressed_off <= 200_000 && compressed_off > 0);
}

#[test]
fn corrupt_and_truncated_input_is_an_error() {
    let enc = s2::encode_value(&sample(5000));
    assert!(s2::decode_value(&enc[..enc.len() / 2]).is_err());
    let mut bad = Vec::new();
    let res = s2::new_reader_sync(std::io::Cursor::new(b"definitely not an s2 stream".to_vec())).read_to_end(&mut bad);
    assert!(res.is_err());
}
