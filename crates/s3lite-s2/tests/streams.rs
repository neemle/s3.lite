//! The framed stream: written with its options, read back, skipped in, and refused when damaged.

use std::io::{self, ErrorKind, Read};
use std::pin::Pin;
use std::task::{Context, Poll};

use s3lite_s2::{
    WriterOption, new_reader, new_reader_sync, new_reader_sync_opts, new_writer, reader_ignore_stream_identifier,
    reader_max_block_size, writer_better_compression, writer_block_size, writer_concurrency, writer_padding,
    writer_padding_seed,
};
use tokio::io::{AsyncReadExt, AsyncWrite};

const IDENTIFIER: &[u8] = b"\xff\x06\x00\x00S2sTwO";

fn text() -> Vec<u8> {
    (0..4000_u32)
        .flat_map(|number| format!("line {number} of the text\n").into_bytes())
        .collect()
}

/// The stream that a writer with the options makes of the data, fed in pieces.
async fn written(data: &[u8], options: Vec<WriterOption>, piece: usize) -> Vec<u8> {
    let (mut reading, writing) = tokio::io::duplex(1 << 16);
    let mut writer = new_writer(writing, options);
    let produce = async {
        for part in data.chunks(piece) {
            assert_eq!(writer.write_from(part).await.expect("written"), part.len());
        }
        writer.close().await.expect("closed");
        writer.close().await.expect("closed twice");
        let late = writer.write_from(b"x").await.expect_err("closed");
        assert_eq!(late.to_string(), "s2: Writer is closed");
        drop(writer);
    };
    let consume = async {
        let mut stream = Vec::new();
        reading.read_to_end(&mut stream).await.expect("the stream");
        stream
    };
    tokio::join!(produce, consume).1
}

fn decoded(stream: &[u8]) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    new_reader_sync(stream).read_to_end(&mut data).map(|_| data)
}

#[tokio::test]
async fn what_is_written_is_read_by_both_readers() {
    let data = text();
    let options = || {
        vec![
            writer_block_size(4 << 10),
            writer_concurrency(2),
            writer_better_compression(),
        ]
    };
    for piece in [100, 5000, data.len()] {
        let stream = written(&data, options(), piece).await;
        assert!(stream.len() < data.len() && stream.starts_with(IDENTIFIER));
        assert!(decoded(&stream).expect("read") == data);
        let mut reader = new_reader(io::Cursor::new(stream), vec![]);
        assert_eq!(reader.read(&mut []).await.expect("nothing asked"), 0);
        let mut back = Vec::new();
        reader.read_to_end(&mut back).await.expect("read");
        assert!(back == data);
    }
}

#[tokio::test]
async fn padding_fills_the_stream_to_a_multiple() {
    for multiple in [1, 7, 512] {
        for length in [1, 2, 3, 4, 5, 6, 7, 500] {
            let data = vec![b'p'; length];
            let options = vec![writer_padding(multiple), writer_padding_seed(1)];
            let stream = written(&data, options.clone(), length).await;
            assert_eq!(stream.len() % multiple, 0, "{multiple} {length}");
            assert_eq!(
                stream,
                written(&data, options, length).await,
                "the same seed, the same padding"
            );
            assert_eq!(decoded(&stream).expect("read"), data);
        }
    }
}

#[tokio::test]
async fn options_out_of_range_fail_every_use() {
    let cases = [
        (
            writer_block_size(100),
            "s2: block size too large. Must be <= 4MB and >=4KB",
        ),
        (writer_concurrency(0), "concurrency must be at least 1"),
        (writer_padding(0), "s2: padding must be at least 1"),
        (writer_padding(5 << 20), "s2: padding must less than 4MB"),
    ];
    for (option, message) in cases {
        let mut writer = new_writer(tokio::io::sink(), vec![option]);
        assert_eq!(writer.write_from(b"x").await.expect_err("refused").to_string(), message);
        assert_eq!(writer.close().await.expect_err("refused").to_string(), message);
        writer.close().await.expect("closed by the first");
    }
}

/// A sink that takes nothing.
struct Full;

impl AsyncWrite for Full {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(0))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_sink_that_takes_nothing_fails_the_writer() {
    let mut writer = new_writer(Full, vec![]);
    writer.write_from(b"buffered").await.expect("buffered");
    let failed = writer.close().await.expect_err("no room");
    assert!(failed.to_string().contains("short write"), "{failed}");
    let mut source = text();
    source.truncate(10);
    let mut writer = new_writer(tokio::io::sink(), vec![]);
    assert_eq!(writer.copy_from(&mut source.as_slice()).await.expect("copied"), 10);
    writer.close().await.expect("closed");
}

/// The checksum of the framed format.
fn checksum(bytes: &[u8]) -> [u8; 4] {
    crc32c::crc32c(bytes)
        .rotate_right(15)
        .wrapping_add(0xa282_ead8)
        .to_le_bytes()
}

fn chunk(kind: u8, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len()).expect("a short body").to_le_bytes();
    [&[kind, length[0], length[1], length[2]], body].concat()
}

/// A chunk that stores the data as it is.
fn stored(data: &[u8]) -> Vec<u8> {
    chunk(1, &[&checksum(data), data].concat())
}

fn stream(chunks: &[Vec<u8>]) -> Vec<u8> {
    [IDENTIFIER.to_vec(), chunks.concat()].concat()
}

#[test]
fn skippable_and_empty_chunks_give_no_data() {
    let bytes = stream(&[
        chunk(0x80, b"skipped"),
        stored(b""),
        chunk(0xfe, b"padding"),
        stored(b"data"),
        IDENTIFIER.to_vec(),
    ]);
    assert_eq!(decoded(&bytes).expect("read"), b"data");
    assert_eq!(decoded(b"").expect("an empty stream"), b"");
    let mut without = Vec::new();
    let bare = stored(b"bare");
    let mut reader = new_reader_sync_opts(bare.as_slice(), vec![reader_ignore_stream_identifier()]);
    assert_eq!(reader.read(&mut []).expect("nothing asked"), 0);
    reader.read_to_end(&mut without).expect("read");
    assert_eq!(without, b"bare");
}

#[test]
fn a_damaged_stream_is_refused_with_its_fault() {
    let large = vec![0; (64 << 10) + 1];
    let cases: [(Vec<u8>, &str); 9] = [
        (stored(b"no identifier"), "corrupt input"),
        (chunk(0xff, b"other!"), "corrupt input"),
        (stream(&[chunk(1, b"abc")]), "corrupt input"),
        (stream(&[chunk(2, b"abcd")]), "unsupported input"),
        (stream(&[chunk(1, b"\0\0\0\0data")]), "crc mismatch"),
        (stream(&[stored(b"cut")])[..15].to_vec(), "corrupt input"),
        (stream(&[])[..2].to_vec(), "corrupt input"),
        (
            [b"\xff\x06\x00\x00sNaPpY".to_vec(), stored(&large)].concat(),
            "corrupt input",
        ),
        (stream(&[chunk(0, &[0; 4])]), "corrupt input"),
    ];
    for (bytes, fault) in cases {
        let refused = decoded(&bytes).expect_err(fault);
        assert_eq!(refused.kind(), ErrorKind::InvalidData, "{fault}");
        assert!(refused.to_string().ends_with(fault), "{refused} for {fault}");
    }
}

#[tokio::test]
async fn the_largest_block_of_a_reader_is_bounded() {
    let bytes = stream(&[stored(b"0123456789")]);
    let mut small = Vec::new();
    let mut reader = new_reader_sync_opts(bytes.as_slice(), vec![reader_max_block_size(4)]);
    assert!(reader.read_to_end(&mut small).is_err());
    for size in [0, 5 << 20] {
        let mut reader = new_reader(io::Cursor::new(bytes.clone()), vec![reader_max_block_size(size)]);
        let refused = reader.read_to_end(&mut small).await.expect_err("out of range");
        assert!(refused.to_string().contains("block size too large"), "{refused}");
    }
}

#[tokio::test]
async fn skipping_drops_bytes_from_the_start() {
    let bytes = stream(&[stored(b"0123"), stored(b"4567"), stored(b"89")]);
    for (count, rest) in [(0, "0123456789"), (3, "3456789"), (4, "456789"), (9, "9"), (10, "")] {
        let mut reader = new_reader(io::Cursor::new(bytes.clone()), vec![]);
        reader.skip(count).expect("a count");
        let mut text = String::new();
        reader.read_to_string(&mut text).await.expect("read");
        assert_eq!(text, rest, "{count}");
    }
    let mut reader = new_reader(io::Cursor::new(bytes), vec![]);
    assert!(reader.skip(-1).is_err());
    reader.skip(11).expect("a count");
    let past = reader.read_to_end(&mut Vec::new()).await.expect_err("past the end");
    assert!(past.to_string().contains("unexpected EOF"), "{past}");
}

/// Gives the bytes one at a time, each after an interruption, then fails.
struct Halting<'a> {
    data: &'a [u8],
    interrupt: bool,
}

impl Read for Halting<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.interrupt = !self.interrupt;
        if self.interrupt {
            return Err(ErrorKind::Interrupted.into());
        }
        let Some((first, rest)) = self.data.split_first() else {
            return Err(ErrorKind::ConnectionReset.into());
        };
        buffer[0] = *first;
        self.data = rest;
        Ok(1)
    }
}

#[test]
fn an_interrupted_source_is_read_again_and_a_failed_one_reported() {
    let bytes = stream(&[stored(b"slow")]);
    let mut reader = new_reader_sync(Halting {
        data: &bytes,
        interrupt: false,
    });
    let mut data = [0; 4];
    reader.read_exact(&mut data).expect("read");
    assert_eq!(&data, b"slow");
    let failed = reader.read(&mut data).expect_err("the source fails");
    assert_eq!(failed.kind(), ErrorKind::ConnectionReset);
}
