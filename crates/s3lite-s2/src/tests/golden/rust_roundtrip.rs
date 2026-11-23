use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;
use crate::tests::golden::gen_go::{decode_all, gen_mixed, gen_random, gen_repeat, gen_text_v, manifest, offsets, range_read, read, rust_compress};
use crate::tests::golden::plain::Plain;
use crate::tests::golden::variant::Variant;

#[test]
fn s2_decoder_rejects_corruption() {
    let case = manifest().cases.into_iter().find(|case| case.name == "text100k_ref").unwrap();
    let good = read(&case.file);
    let plain = case.plain.bytes();
    // flipped payload byte => CRC / decode error, never silently wrong data
    let mut bad = good.clone();
    let at = bad.len() / 2;
    bad[at] ^= 0x55;
    let mut out = Vec::new();
    let res = s2::new_reader_sync(std::io::Cursor::new(bad)).read_to_end(&mut out);
    assert!(res.is_err() || out != plain, "corruption must be detected");
    assert!(res.is_err(), "CRC must catch a flipped byte");
    // truncated stream
    let res = s2::new_reader_sync(std::io::Cursor::new(good[..good.len() - 7].to_vec())).read_to_end(&mut Vec::new());
    assert!(res.is_err());
    // not an s2 stream at all
    assert!(s2::new_reader_sync(std::io::Cursor::new(b"hello world".to_vec())).read_to_end(&mut Vec::new()).is_err());
}

// ---------------------------------------------------------------------------------------------
// Rust -> Rust
// ---------------------------------------------------------------------------------------------

pub(super) fn mixed(size: usize) -> Vec<u8> {
    Plain { r#gen: "mixed".into(), size, seed: 7, seg: 0 }.bytes()
}

fn variants() -> Vec<Variant> {
    vec![
        ("srv_text100k", gen_text_v(100_000, 5, 64), vec![s2::writer_better_compression()]),
        ("srv_mixed2200k", mixed(2_200_000), vec![s2::writer_better_compression()]),
        ("fast_mixed1200k", mixed(1_200_000), vec![]),
        ("pad256_mixed1100k", mixed(1_100_000), vec![s2::writer_padding(256), s2::writer_better_compression()]),
        ("pad256_tiny100", gen_text_v(100, 4, 64), vec![s2::writer_padding(256), s2::writer_better_compression()]),
        ("meta128k_mixed1m", mixed(1_000_000), vec![s2::writer_block_size(128 << 10), s2::writer_concurrency(2)]),
        ("blk4k_mixed200k", mixed(200_000), vec![s2::writer_block_size(4 << 10)]),
        ("repeat_long_offsets", gen_repeat(1_000_000, 8, 70_000), vec![s2::writer_better_compression()]),
        ("repeat_period1000_4mblock", gen_repeat(3_000_000, 9, 1000), vec![s2::writer_block_size(4 << 20), s2::writer_better_compression()]),
        ("random66k", gen_random(66_000, 6), vec![s2::writer_better_compression()]),
        ("tiny1", gen_random(1, 2), vec![s2::writer_better_compression()]),
        ("tiny31_32_33", gen_text_v(33, 3, 64), vec![s2::writer_better_compression()]),
    ]
}

#[test]
fn rust_streams_roundtrip_all_variants() {
    for (name, plain, options) in variants() {
        for chunk in [32 << 10, 1 << 20, 4 << 20, 777] {
            let (out, index) = rust_compress(&plain, options.clone(), chunk);
            assert_eq!(decode_all(&out), plain, "{name} chunk {chunk}");
            if !index.is_empty() {
                let stripped = s2::remove_index_headers(&index);
                assert!(!stripped.is_empty(), "{}", name);
                for off in offsets(plain.len()) {
                    let n = 20_000.min(plain.len() - off as usize);
                    assert!(range_read(&out, &stripped, off, n) == plain[off as usize..off as usize + n], "{name} chunk {chunk} range {off}");
                }
            }
        }
    }
}

#[test]
fn rust_writer_matches_go_semantics() {
    let plain = mixed(1_100_000);
    // padding: output is a multiple of 256, index says TotalCompressed = -1, padding is a skippable chunk
    let (out, idx) = rust_compress(&plain, vec![s2::writer_padding(256), s2::writer_better_compression()], 32 << 10);
    assert_eq!(out.len() % 256, 0);
    assert_eq!(decode_all(&out), plain);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!((ix.total_uncompressed, ix.total_compressed), (plain.len() as i64, -1));
    // CloseIndex does not put the index into the stream (s3.lite stores it in xl.meta)
    let (out, idx) = rust_compress(&plain, vec![s2::writer_better_compression()], 32 << 10);
    let mut ix = s2::Index::default();
    ix.load(&idx).unwrap();
    assert_eq!(ix.total_compressed, out.len() as i64);
    // block size bounds follow Go (>= 4KiB, <= 4MiB) and are reported on first use
    let mut w = s2::new_writer(Sink::default(), vec![s2::writer_block_size(1024)]);
    assert!(block_on(w.write_from(b"x")).is_err());
    // empty stream writes nothing, like Go
    let (out, _) = rust_compress(&[], vec![s2::writer_better_compression()], 1);
    assert!(out.is_empty());
}

#[test]
fn rust_blocks_roundtrip() {
    let inputs: Vec<Vec<u8>> = vec![
        vec![],
        b"x".to_vec(),
        gen_text_v(100, 4, 64),
        gen_text_v(100_000, 5, 64),
        gen_random(5000, 6),
        gen_repeat(1_000_000, 8, 70_000),
        gen_repeat(3_000_000, 9, 1000),
        gen_mixed(500_000, 10),
        vec![0u8; 5 << 20],
    ];
    for input in inputs {
        let encoded = s2::encode_value(&input);
        assert_eq!(s2::decode_value(&encoded).unwrap(), input, "Encode len {}", input.len());
    }
    // repeats and long offsets must actually be used (compression ratio proves it)
    let length = s2::encode_value(&gen_repeat(1_000_000, 8, 70_000)).len();
    assert!(length < 120_000, "long-offset repeat block is {length} bytes");
    assert!(s2::encode_value(&gen_repeat(3_000_000, 9, 1000)).len() < 3_000);
}

#[test]
fn queue_store_block_roundtrip_with_go_block() {
    // internal/store/queuestore.go: os.WriteFile(path, s2.Encode(nil, b)) / s2.Decode on load.
    let case = manifest().cases.into_iter().find(|case| case.name == "block_encode_text100").unwrap();
    assert_eq!(s2::decode_value(&read(&case.file)).unwrap(), case.plain.bytes());
}
