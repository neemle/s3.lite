//! The index of a stream: built by the writer, loaded, searched, stripped of its frame, and refused when damaged.

use s3lite_s2::{
    Index, WriterOption, new_writer, remove_index_headers, restore_index_headers, writer_block_size, writer_padding,
};

/// The index chunk and the length of the stream that the writer makes of so many zero bytes.
async fn indexed(length: usize, options: Vec<WriterOption>) -> Vec<u8> {
    let mut writer = new_writer(tokio::io::sink(), options);
    writer.write_from(&vec![0; length]).await.expect("written");
    let (index, closed) = writer.close_index().await;
    closed.expect("closed");
    index
}

fn loaded(bytes: &[u8]) -> Index {
    let mut index = Index::default();
    let rest = index.load(bytes).expect("an index");
    assert!(rest.is_empty());
    index
}

#[tokio::test]
async fn an_index_finds_the_block_before_an_offset() {
    let total = 5 << 20;
    let index = loaded(&indexed(total, vec![writer_block_size(1 << 20)]).await);
    assert_eq!(index.total_uncompressed, total as i64);
    assert!(index.total_compressed > 0);
    let (start, first) = index.find(0).expect("the start");
    assert_eq!(first, 0);
    let (compressed, uncompressed) = index.find((3 << 20) + 1).expect("inside");
    assert!(
        uncompressed == 3 << 20 && compressed > start,
        "{compressed} {uncompressed}"
    );
    assert_eq!(index.find(-1).expect("from the end").1, 4 << 20);
    assert!(index.find(total as i64 + 1).is_err());
    assert!(index.find(-(total as i64) - 1).is_err());
    assert!(Index::default().find(0).is_ok_and(|found| found == (0, 0)));
}

#[tokio::test]
async fn small_blocks_are_thinned_and_uneven_ones_listed() {
    let index = loaded(&indexed(3 << 20, vec![writer_block_size(4 << 10)]).await);
    assert_eq!(index.find(1 << 20).expect("inside").1, 1 << 20);
    // blocks that do not reach the next megabyte leave entries at uneven offsets
    let uneven = loaded(&indexed(8 << 20, vec![writer_block_size(768 << 10)]).await);
    assert_eq!(uneven.find(2 << 20).expect("inside").1, 1536 << 10);
    // a padded stream does not tell its compressed size
    let padded = loaded(&indexed(100, vec![writer_padding(64)]).await);
    assert_eq!((padded.total_uncompressed, padded.total_compressed), (100, -1));
}

#[tokio::test]
async fn the_frame_of_an_index_is_removed_and_restored() {
    let bytes = indexed(5 << 20, vec![writer_block_size(1 << 20)]).await;
    let bare = remove_index_headers(&bytes);
    assert!(!bare.is_empty() && bare.len() < bytes.len());
    assert_eq!(restore_index_headers(&bare), bytes);
    assert!(restore_index_headers(&[]).is_empty());
    let mut other_kind = bytes.clone();
    other_kind[0] = 0;
    let mut short_length = bytes.clone();
    short_length[1..4].copy_from_slice(&[5, 0, 0]);
    let mut other_header = bytes.clone();
    other_header[4] = b'x';
    for damaged in [
        &bytes[..10],
        &other_kind,
        &short_length,
        &other_header,
        &bytes[..bytes.len() - 1],
    ] {
        assert!(remove_index_headers(damaged).is_empty(), "{damaged:?}");
    }
}

fn varint(value: i64) -> Vec<u8> {
    let mut unsigned = ((value << 1) ^ (value >> 63)) as u64;
    let mut bytes = Vec::new();
    while unsigned >= 0x80 {
        bytes.push(unsigned as u8 | 0x80);
        unsigned >>= 7;
    }
    bytes.push(unsigned as u8);
    bytes
}

/// An index chunk with these numbers after its header.
fn chunk(numbers: &[i64], tail: &[u8]) -> Vec<u8> {
    let body: Vec<u8> = numbers.iter().flat_map(|number| varint(*number)).collect();
    let body = [b"s2idx\0".as_slice(), &body, tail].concat();
    let length = u8::try_from(body.len()).expect("a short body");
    [&[0x99, length, 0, 0], body.as_slice()].concat()
}

fn refusal(bytes: &[u8]) -> String {
    Index::default().load(bytes).expect_err("damaged").to_string()
}

#[test]
fn a_damaged_index_is_refused_with_its_fault() {
    const PADDING: &[u8] = &[0; 20];
    let corrupt: [Vec<u8>; 11] = [
        chunk(&[-1], PADDING),
        chunk(&[1, 1, -1], PADDING),
        chunk(&[1, 1, 1, -1], PADDING),
        chunk(&[1, 1, 1, 70_000], PADDING),
        // the mark of listed offsets is neither yes nor no
        chunk(&[1, 1, 1, 0], &[2; 20]),
        // an offset below zero, and one that does not grow
        chunk(&[1, 1, 1, 1], &[[1, 1].as_slice(), PADDING].concat()),
        chunk(&[1, 1, 0, 2], &[0; 20]),
        chunk(&[1, 1, 1, 1], &[0, 1, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9]),
        chunk(&[1, 1, 1, 0], &[0; 20]),
        chunk(&[], &[0x80; 20]),
        chunk(&[1], &[0x80; 20]),
    ];
    for bytes in corrupt {
        assert_eq!(refusal(&bytes), "s2: corrupt input", "{bytes:?}");
    }
    let good = chunk(&[1, 1, 1, 0], &[[0, 0, 0, 0, 0].as_slice(), b"\0xdi2s"].concat());
    assert_eq!(Index::default().load(&good).expect("an index"), b"");
    let cut = "unexpected EOF";
    assert!(refusal(&good[..8]).contains(cut));
    assert!(refusal(&good[..good.len() - 1]).contains(cut));
    assert!(refusal(&chunk(&[1, 1, 1, 0], &[0; 8])).contains(cut));
    assert!(refusal(&chunk(&[1, 1, 1, 0], &[])).contains(cut));
    let mut other = good.clone();
    other[0] = 0;
    assert_eq!(refusal(&other), "s2: corrupt input");
    let mut unknown = good.clone();
    unknown[4] = b'x';
    assert_eq!(refusal(&unknown), "s2: unsupported input");
}
