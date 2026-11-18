//! Reed-Solomon coding: construction guards, encode / reconstruct round trips, shard arithmetic and the block writer.
use crate::common::*;
use s3lite_erasure::cmd::{get_data_block_len, write_data_blocks, new_erasure};
use s3lite_testkit::catch_panic;

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + 7) as u8).collect()
}

#[test]
fn new_erasure_refuses_nonsense_geometry() {
    let c = ctx();
    assert!(new_erasure(&c, 0, 2, 1 << 20).is_err(), "no data shards");
    assert!(
        new_erasure(&c, 2, 2, 0).is_err(),
        "zero block size would divide by zero downstream"
    );
    assert!(new_erasure(&c, 2, 2, -5).is_err(), "negative block size");
    assert!(new_erasure(&c, 200, 100, 1 << 20).is_err(), "more than 256 shards");
    assert!(
        new_erasure(&c, 4, 0, 1 << 20).is_ok(),
        "no parity is a legal single-copy layout"
    );
}

#[test]
fn shard_arithmetic_follows_the_block_layout() {
    let e = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    assert_eq!(e.shard_size(), (1 << 20) / 4);
    assert_eq!(e.shard_file_size(0), 0);
    assert_eq!(e.shard_file_size(-1), -1);
    // two full blocks and a 5-byte tail: 2 * shard + ceil(5 / 4)
    let total = 2 * (1 << 20) + 5;
    assert_eq!(e.shard_file_size(total), 2 * e.shard_size() + 2);
    // reading the first byte needs one shard block, capped by the file size
    assert_eq!(e.shard_file_offset(0, 1, total), e.shard_size());
    assert_eq!(e.shard_file_offset(0, total, total), e.shard_file_size(total));
}

#[test]
fn encode_then_reconstruct_data_shards_after_losing_up_to_parity_shards() {
    let e = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let data = payload(10_001);
    let shards = e.encode_data(&ctx(), &data).unwrap();
    assert_eq!(shards.len(), 6);
    for lost in [vec![0usize], vec![1, 3], vec![0, 5], vec![4, 5]] {
        let mut partial = shards.clone();
        for i in &lost {
            partial[*i] = Vec::new();
        }
        e.decode_data_blocks(&mut partial).unwrap();
        let mut out = Vec::new();
        for s in &partial[..4] {
            out.extend_from_slice(s);
        }
        out.truncate(data.len());
        assert_eq!(out, data, "lost shards {lost:?}");
    }
}

#[test]
fn losing_more_than_parity_shards_is_an_error() {
    let e = new_erasure(&ctx(), 4, 2, 1 << 20).unwrap();
    let mut shards = e.encode_data(&ctx(), &payload(4096)).unwrap();
    for i in [0, 1, 2] {
        shards[i] = Vec::new();
    }
    assert!(e.decode_data_blocks(&mut shards).is_err());
}

#[test]
fn reconstruct_rebuilds_parity_shards_too() {
    let e = new_erasure(&ctx(), 3, 2, 1 << 20).unwrap();
    let shards = e.encode_data(&ctx(), &payload(999)).unwrap();
    let mut partial = shards.clone();
    partial[0] = Vec::new();
    partial[4] = Vec::new();
    e.decode_data_and_parity_blocks(&ctx(), &mut partial).unwrap();
    assert_eq!(partial, shards);
}

#[test]
fn empty_payload_encodes_to_empty_shards_and_decodes_to_nothing() {
    let e = new_erasure(&ctx(), 2, 2, 1 << 20).unwrap();
    let mut shards = e.encode_data(&ctx(), &[]).unwrap();
    assert_eq!(shards, vec![Vec::<u8>::new(); 4]);
    e.decode_data_blocks(&mut shards).unwrap();
}

#[test]
fn data_block_len_sums_only_the_data_shards() {
    let blocks = vec![vec![0u8; 3], vec![0u8; 4], vec![0u8; 100]];
    assert_eq!(get_data_block_len(&blocks, 2), 7);
    assert_eq!(get_data_block_len(&blocks, 0), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_data_blocks_writes_the_requested_window() {
    let blocks = vec![vec![1u8, 2, 3, 4], vec![5u8, 6, 7, 8], vec![9u8; 4]];
    let mut out = Vec::new();
    let n = write_data_blocks(&mut out, &blocks, 2, 3, 4).await.unwrap();
    assert_eq!((n, out.as_slice()), (4, &[4u8, 5, 6, 7][..]));
}

// io.Writer contract: a bounded pipe (the ILM transition and replication pipes) takes fewer bytes than offered per
// AsyncWrite::write; the block writer must keep going until all of the window is written (live smoke: every ILM transition
// failed with LessData because a short write was counted as the whole block).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_data_blocks_survives_short_writes_of_a_bounded_pipe() {
    use tokio::io::AsyncReadExt;
    let blocks = vec![payload(40_000), payload(40_000), vec![9u8; 40_000]];
    let (mut sender, mut receiver) = tokio::io::duplex(7);
    let reader = tokio::spawn(async move {
        let mut got = Vec::new();
        receiver.read_to_end(&mut got).await.unwrap();
        got
    });
    let n = write_data_blocks(&mut sender, &blocks, 2, 100, 60_000).await.unwrap();
    drop(sender);
    let got = reader.await.unwrap();
    let want: Vec<u8> = blocks[0].iter().chain(blocks[1].iter()).copied().skip(100).take(60_000).collect();
    assert_eq!(n, 60_000);
    assert!(got == want, "the pipe saw {} bytes, the window has {}", got.len(), want.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_data_blocks_rejects_bad_arguments() {
    let blocks = vec![vec![1u8; 4], vec![2u8; 4]];
    let mut out = Vec::new();
    assert!(
        write_data_blocks(&mut out, &blocks, 2, -1, 1).await.is_err(),
        "negative offset"
    );
    assert!(
        write_data_blocks(&mut out, &blocks, 2, 0, -1).await.is_err(),
        "negative length"
    );
    assert!(
        write_data_blocks(&mut out, &blocks, 3, 0, 1).await.is_err(),
        "fewer shards than data blocks"
    );
    assert!(
        write_data_blocks(&mut out, &blocks, 2, 0, 9).await.is_err(),
        "length beyond the data"
    );
    assert!(out.is_empty());
}

#[test]
fn hostile_geometry_never_panics() {
    for (d, p, bs) in [
        (1usize, 0usize, 1i64),
        (1, 255, 1),
        (255, 1, 1),
        (3, 3, i64::MAX),
        (7, 1, 3),
    ] {
        let r = catch_panic(|| {
            if let Ok(e) = new_erasure(&ctx(), d, p, bs) {
                let _ = e.shard_size();
                let _ = e.shard_file_size(i64::MAX / 2);
                let _ = e.shard_file_offset(0, 10, 100);
            }
        });
        assert!(r.is_ok(), "({d},{p},{bs}): {r:?}");
    }
}
