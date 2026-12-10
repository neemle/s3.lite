use super::*;

const CORRUPT: &str = "s2: corrupt input";

pub(super) fn chunk(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind, 0, 0, 0];
    set_chunk_length(&mut bytes, body.len());
    bytes.extend_from_slice(body);
    bytes
}

/// An uncompressed data chunk.
fn stored(data: &[u8]) -> Vec<u8> {
    chunk(0x01, &[&crc(data).to_le_bytes()[..], data].concat())
}

/// A compressed data chunk.
fn compressed(data: &[u8]) -> Vec<u8> {
    chunk(0x00, &[&crc(data).to_le_bytes()[..], &s2::encode_value(data)].concat())
}

fn snappy_identifier() -> Vec<u8> {
    chunk(0xff, b"sNaPpY")
}

fn stream_of(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut stream = MAGIC_CHUNK.to_vec();
    for chunk in chunks {
        stream.extend_from_slice(chunk);
    }
    stream
}

pub(super) fn decode_sync(stream: &[u8], options: Vec<s2::ReaderOption>) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    s2::new_reader_sync_opts(Source::new(stream), options).read_to_end(&mut out).map(|_| out)
}

fn decode_async(stream: &[u8], options: Vec<s2::ReaderOption>, skip: i64) -> std::io::Result<Vec<u8>> {
    let mut reader = s2::new_reader(Source::new(stream), options);
    reader.skip(skip).unwrap();
    let mut out = Vec::new();
    block_on(reader.read_to_end(&mut out)).map(|_| out)
}

/// Both readers must fail with the same message.
fn assert_fails(stream: &[u8], options: Vec<s2::ReaderOption>, message: &str) {
    assert_eq!(decode_sync(stream, options.clone()).unwrap_err().to_string(), message);
    assert_eq!(decode_async(stream, options, 0).unwrap_err().to_string(), message);
}

#[test]
fn chunks_of_every_kind_decode_in_both_readers() {
    let text = "hello world ".repeat(50).into_bytes();
    let plain = random_bytes(300, 1);
    let stream = stream_of(&[
        compressed(&text),
        stored(&plain),
        stored(&[]),
        chunk(0xfe, &[0; 9]),
        chunk(0x80, b"user data"),
        chunk(0x99, b"an index"),
        compressed(&text),
    ]);
    let expected = [&text[..], &plain, &text].concat();
    assert_eq!(decode_sync(&stream, vec![]).unwrap(), expected);
    assert_eq!(decode_async(&stream, vec![], 0).unwrap(), expected);
    // a reader asked for one byte at a time sees the same bytes
    let mut reader = s2::new_reader_sync(Source::new(&stream));
    let mut byte = [0u8; 1];
    let mut collected = Vec::new();
    while reader.read(&mut byte).unwrap() == 1 {
        collected.push(byte[0]);
    }
    assert_eq!(collected, expected);
    assert_eq!(reader.read(&mut byte).unwrap(), 0, "the end stays the end");
    assert_eq!(reader.read(&mut []).unwrap(), 0, "an empty buffer reads nothing");
}

#[test]
fn an_empty_stream_and_a_stream_of_only_the_identifier_are_empty() {
    assert!(decode_sync(&[], vec![]).unwrap().is_empty());
    assert!(decode_async(&[], vec![], 0).unwrap().is_empty());
    assert!(decode_sync(MAGIC_CHUNK, vec![]).unwrap().is_empty());
}

#[test]
fn malformed_framing_is_corrupt() {
    assert_fails(&stored(b"data"), vec![], CORRUPT);
    assert_fails(&chunk(0xff, b"S2sTwo"), vec![], CORRUPT);
    assert_fails(&stream_of(&[vec![0x01, 0]]), vec![], CORRUPT);
    assert_fails(&stream_of(&[chunk(0x01, &[0; 10])[..8].to_vec()]), vec![], CORRUPT);
    assert_fails(&stream_of(&[chunk(0x01, &[1, 2, 3])]), vec![], CORRUPT);
    assert_fails(&stream_of(&[chunk(0x00, &[&crc(b"x").to_le_bytes()[..], &[0xff; 12][..]].concat())]), vec![], CORRUPT);
    let mut wrong_crc = stored(b"data");
    wrong_crc[4] ^= 1;
    assert_fails(&stream_of(&[wrong_crc]), vec![], "s2: corrupt input, crc mismatch");
    assert_fails(&stream_of(&[chunk(0x02, b"reserved")]), vec![], "s2: unsupported input");
}

#[test]
fn a_bad_checksum_leaves_only_the_already_validated_bytes_in_the_output() {
    let accepted = b"the first part of the report\n";
    let rejected = b"the next part of the report\n";
    let mut damaged = stored(rejected);
    damaged[4] ^= 1;
    let stream = stream_of(&[stored(accepted), damaged]);

    let mut sync_output = Vec::new();
    let sync_error = s2::new_reader_sync(Source::new(&stream)).read_to_end(&mut sync_output).unwrap_err();
    assert_eq!(sync_error.to_string(), "s2: corrupt input, crc mismatch");
    assert_eq!(sync_output, accepted);

    let mut async_output = Vec::new();
    let mut reader = s2::new_reader(Source::new(&stream), vec![]);
    let async_error = block_on(reader.read_to_end(&mut async_output)).unwrap_err();
    assert_eq!(async_error.to_string(), "s2: corrupt input, crc mismatch");
    assert_eq!(async_output, accepted);
}

#[test]
fn reader_options_are_validated_and_applied() {
    let message = "s2: block size too large. Must be <= 4MB and > 0";
    assert_fails(MAGIC_CHUNK, vec![s2::reader_max_block_size(0)], message);
    assert_fails(MAGIC_CHUNK, vec![s2::reader_max_block_size((4 << 20) + 1)], message);
    // blocks above the limit are corrupt
    assert_eq!(decode_sync(&stream_of(&[stored(&[7; 100])]), vec![s2::reader_max_block_size(100)]).unwrap(), vec![7; 100]);
    assert_fails(&stream_of(&[stored(&[7; 101])]), vec![s2::reader_max_block_size(100)], CORRUPT);
    // a stream that starts in the middle is accepted when the identifier is not required
    let without_identifier = [stored(b"abc"), stored(b"def")].concat();
    assert_eq!(decode_sync(&without_identifier, vec![s2::reader_ignore_stream_identifier()]).unwrap(), b"abcdef");
    assert_eq!(decode_async(&without_identifier, vec![s2::reader_ignore_stream_identifier()], 3).unwrap(), b"def");
}

#[test]
fn a_snappy_stream_has_blocks_of_at_most_64_kib() {
    let ok = [snappy_identifier(), stored(&vec![1u8; 1 << 16])].concat();
    assert_eq!(decode_sync(&ok, vec![]).unwrap().len(), 1 << 16);
    let too_large = [snappy_identifier(), stored(&vec![1u8; (1 << 16) + 1])].concat();
    assert_fails(&too_large, vec![], CORRUPT);
    // an S2 stream may have larger blocks
    assert_eq!(decode_sync(&stream_of(&[stored(&vec![1u8; (1 << 16) + 1])]), vec![]).unwrap().len(), (1 << 16) + 1);
}

#[test]
fn skip_drops_whole_blocks_and_part_of_a_block() {
    let stream = stream_of(&[stored(&[1; 100]), stored(&[2; 100]), stored(&[3; 100])]);
    assert_eq!(decode_async(&stream, vec![], 250).unwrap(), vec![3; 50]);
    assert_eq!(decode_async(&stream, vec![], 100).unwrap().len(), 200);
    assert_eq!(decode_async(&stream, vec![], 120).unwrap().len(), 180);
    assert_eq!(decode_async(&stream, vec![], 300).unwrap(), Vec::<u8>::new());
    // past the end of the stream
    let error = decode_async(&stream, vec![], 301).unwrap_err();
    assert_eq!(error.to_string(), "unexpected EOF");
    let mut reader = s2::new_reader(Source::new(&stream), vec![]);
    assert_eq!(reader.skip(-1).unwrap_err().to_string(), "attempted negative skip");
}

#[test]
fn the_async_reader_waits_for_its_source_and_reports_its_failures() {
    let plain = random_bytes(500, 2);
    let stream = stream_of(&[stored(&plain)]);
    let mut reader = s2::new_reader(Source::new(&stream).pending_first(), vec![]);
    let mut out = Vec::new();
    block_on(reader.read_to_end(&mut out)).unwrap();
    assert_eq!(out, plain);
    // a read into an empty buffer is immediate
    assert_eq!(block_on(reader.read(&mut [])).unwrap(), 0);
    // a failing source
    let mut broken = s2::new_reader(Source::broken(), vec![]);
    assert_eq!(block_on(broken.read_to_end(&mut Vec::new())).unwrap_err().to_string(), "source failed");
    // small reads take a block piece by piece
    let mut reader = s2::new_reader(Source::new(&stream), vec![]);
    let mut piece = [0u8; 7];
    assert_eq!(block_on(reader.read(&mut piece)).unwrap(), 7);
    assert_eq!(&piece, &plain[..7]);
}

#[test]
fn the_sync_reader_retries_interrupted_reads_and_reports_failures() {
    let plain = random_bytes(500, 3);
    let stream = stream_of(&[stored(&plain)]);
    let mut out = Vec::new();
    s2::new_reader_sync(Source::new(&stream).interrupting()).read_to_end(&mut out).unwrap();
    assert_eq!(out, plain);
    assert_eq!(s2::new_reader_sync(Source::broken()).read_to_end(&mut Vec::new()).unwrap_err().to_string(), "source failed");
}
