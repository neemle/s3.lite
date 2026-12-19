//! The data path: `Erasure::Encode` through bitrot writers onto real drives, `Decode` through bitrot readers (windows,
//! lost and corrupted shards) and `Heal` of a lost shard.
use crate::common::*;
use s3lite_erasure::cmd::{
    close_bitrot_writers, new_bitrot_reader, new_bitrot_writer, new_streaming_bitrot_writer_buffer, DecodeRequest, EncodeSink, Erasure, new_erasure, ReadPlan, DecodeRange, ReaderAtShared, ShardFileSpec, ShardReadSpec, ShardWriter,
};
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
use std::sync::Arc;

const BUCKET: &str = "bucket";
const FILE: &str = "obj/part.1";
const BLOCK: i64 = 128;
const DATA: usize = 4;
const PARITY: usize = 2;

type Writers = Vec<Option<ShardWriter>>;

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7 + i / 3) % 251) as u8).collect()
}

fn erasure() -> Erasure {
    new_erasure(&ctx(), DATA, PARITY, BLOCK).unwrap()
}

async fn drives() -> Vec<Drive> {
    let ds = open_drives("pipe", DATA + PARITY);
    for data in &ds {
        data.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    }
    ds
}

fn writers(ds: &[Drive], erasure: &Erasure, total: i64, skip: &[usize]) -> Writers {
    ds.iter()
        .enumerate()
        .map(|(i, item)| {
            if skip.contains(&i) {
                return None;
            }
            Some(new_bitrot_writer(item.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: erasure.shard_file_size(total).unwrap(), shard_size: erasure.shard_size().unwrap() }, shard_io()))
        })
        .collect()
}

async fn encode(ds: &[Drive], erasure: &Erasure, data: &[u8], skip: &[usize], quorum: i64) -> anyhow::Result<i64> {
    let total = data.len() as i64;
    let mut ws = writers(ds, erasure, total, skip);
    let mut source = std::io::Cursor::new(data.to_vec());
    let mut buffer = vec![0u8; BLOCK as usize];
    let res = erasure.encode_value(&ctx(), &mut source, EncodeSink { writers: &mut ws, quorum }, &mut buffer).await;
    close_bitrot_writers(&mut ws).await;
    res
}

/// The part of an object a read covers: `len` bytes from `off` of an object of `total` bytes.
#[derive(Clone, Copy)]
struct Window {
    off: i64,
    len: i64,
    total: i64,
}

fn readers(ds: &[Drive], erasure: &Erasure, window: Window, skip: &[usize]) -> Vec<Option<ReaderAtShared>> {
    let till = erasure.shard_file_offset(window.off, window.len, window.total).unwrap();
    ds.iter()
        .enumerate()
        .map(|(i, item)| {
            if skip.contains(&i) {
                return None;
            }
            let bitrot_reader = new_bitrot_reader(item.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: till, algo: HIGHWAY_HASH256_S, shard_size: erasure.shard_size().unwrap() }, Vec::new());
            Some(Arc::new(tokio::sync::Mutex::new(bitrot_reader)))
        })
        .collect()
}

async fn decode(ds: &[Drive], erasure: &Erasure, window: Window, skip: &[usize]) -> (Vec<u8>, Option<anyhow::Error>) {
    let rs = readers(ds, erasure, window, skip);
    let mut out: Vec<u8> = Vec::new();
    let prefer = vec![false; ds.len()];
    let (n, err) = erasure.decode_value(&ctx(), &mut out, rs.clone(), &DecodeRequest { range: DecodeRange { offset: window.off, length: window.len }, plan: ReadPlan { total_length: window.total, prefer: &prefer } }).await;
    assert!(
        err.is_some() || n as usize == out.len(),
        "the count matches what was written"
    );
    (out, err)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encode_writes_equal_shard_files_and_decode_returns_the_payload() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(1000);
    assert_eq!(encode(&ds, &test_erasure, &data, &[], 5).await.unwrap(), 1000);
    let want = (test_erasure.shard_file_size(1000).unwrap() + 32 * ((test_erasure.shard_file_size(1000).unwrap() + test_erasure.shard_size().unwrap() - 1) / test_erasure.shard_size().unwrap())) as u64;
    for test_data in &ds {
        assert_eq!(
            std::fs::metadata(test_data.path("bucket/obj/part.1")).unwrap().len(),
            want,
            "shard file incl. hashes"
        );
    }
    let (out, error) = decode(&ds, &test_erasure, Window { off: 0, len: 1000, total: 1000 }, &[]).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(out, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_serves_arbitrary_windows() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(1000);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();
    for (off, len) in [
        (0i64, 1i64),
        (127, 2),
        (128, 128),
        (500, 333),
        (999, 1),
        (0, 1000),
        (130, 0),
    ] {
        let (out, error) = decode(&ds, &test_erasure, Window { off, len, total: 1000 }, &[]).await;
        assert!(error.is_none(), "window {off}+{len}: {error:?}");
        assert_eq!(out, data[off as usize..(off + len) as usize], "window {off}+{len}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_survives_parity_many_lost_or_corrupted_shards() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(777);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();

    // two drives answer nothing
    let (out, error) = decode(&ds, &test_erasure, Window { off: 0, len: 777, total: 777 }, &[0, 3]).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(out, data);

    // one drive is gone, another holds a flipped byte in its second block: bitrot demotes it, the payload is still
    // served from the other shards and the error asks the caller to heal (as the decoder does)
    let path = ds[1].path("bucket/obj/part.1");
    let mut raw = std::fs::read(&path).unwrap();
    raw[32 + test_erasure.shard_size().unwrap() as usize + 32 + 2] ^= 0x10;
    std::fs::write(&path, raw).unwrap();
    let (out, error) = decode(&ds, &test_erasure, Window { off: 0, len: 777, total: 777 }, &[5]).await;
    assert_eq!(out, data);
    assert!(s3lite_errkit::has(
        &error.expect("bitrot is reported for healing"),
        &s3lite_types::cmd::StorageError::FileCorrupt
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_with_too_few_shards_reports_an_error() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(500);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();
    let (_, error) = decode(&ds, &test_erasure, Window { off: 0, len: 500, total: 500 }, &[0, 1, 2]).await;
    assert!(error.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encode_honours_the_write_quorum() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(300);
    assert_eq!(
        encode(&ds, &test_erasure, &data, &[4], 5).await.unwrap(),
        300,
        "one missing writer is within quorum 5 of 6"
    );
    let ds2 = drives().await;
    assert!(
        encode(&ds2, &test_erasure, &data, &[3, 4, 5], 4).await.is_err(),
        "3 missing writers lose quorum 4"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_rewrites_a_lost_shard_identically() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(900);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();
    let path = ds[2].path("bucket/obj/part.1");
    let original = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    let rs = readers(&ds, &test_erasure, Window { off: 0, len: 900, total: 900 }, &[2]);
    let mut ws: Writers = (0..ds.len()).map(|_| None).collect();
    ws[2] = Some(new_bitrot_writer(ds[2].api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: test_erasure.shard_file_size(900).unwrap(), shard_size: test_erasure.shard_size().unwrap() }, shard_io()));
    let prefer = vec![false; ds.len()];
    test_erasure.heal(&ctx(), &mut ws, rs, &ReadPlan { total_length: 900, prefer: &prefer }).await.unwrap();
    close_bitrot_writers(&mut ws).await;
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the healed shard equals the original byte for byte"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_object_encodes_to_nothing() {
    let ds = drives().await;
    let test_erasure = erasure();
    assert_eq!(encode(&ds, &test_erasure, &[], &[], 5).await.unwrap(), 0);
    let (out, error) = decode(&ds, &test_erasure, Window { off: 0, len: 0, total: 0 }, &[]).await;
    assert!(error.is_none() && out.is_empty());
}

/// Encodes `data` into in-memory streaming shard writers (the inline-data path).
async fn encode_to_memory(erasure: &Erasure, data: &[u8], n: usize) -> (Vec<Arc<std::sync::Mutex<Vec<u8>>>>, anyhow::Result<i64>) {
    let bufs: Vec<_> = (0..n).map(|_| Arc::new(std::sync::Mutex::new(Vec::new()))).collect();
    let mut ws: Writers =
        bufs.iter().map(|buf| Some(new_streaming_bitrot_writer_buffer(buf.clone(), erasure.shard_size().unwrap()))).collect();
    let mut source = std::io::Cursor::new(data.to_vec());
    let mut buffer = vec![0u8; BLOCK as usize];
    let res = erasure.encode_value(&ctx(), &mut source, EncodeSink { writers: &mut ws, quorum: 5 }, &mut buffer).await;
    close_bitrot_writers(&mut ws).await;
    (bufs, res)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_shard_writers_produce_the_bytes_of_the_drive_shard_files() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(1000);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();
    let (bufs, res) = encode_to_memory(&test_erasure, &data, ds.len()).await;
    assert_eq!(res.unwrap(), 1000);
    for (i, test_data) in ds.iter().enumerate() {
        let on_disk = std::fs::read(test_data.path("bucket/obj/part.1")).unwrap();
        assert_eq!(*bufs[i].lock().unwrap(), on_disk, "shard {i}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_into_a_blocking_std_sink_returns_the_payload() {
    let ds = drives().await;
    let test_erasure = erasure();
    let data = payload(777);
    encode(&ds, &test_erasure, &data, &[], 5).await.unwrap();
    let rs = readers(&ds, &test_erasure, Window { off: 100, len: 500, total: 777 }, &[1]);
    let mut sink = Vec::<u8>::new();
    let prefer = vec![false; ds.len()];
    let (n, error) = test_erasure.decode_value(&ctx(), &mut sink, rs, &DecodeRequest { range: DecodeRange { offset: 100, length: 500 }, plan: ReadPlan { total_length: 777, prefer: &prefer } }).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(n, 500);
    assert_eq!(sink, &data[100..600]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_into_a_pipe_streams_while_the_reader_consumes() {
    use tokio::io::AsyncReadExt;
    let ds = drives().await;
    let entry = erasure();
    let data = payload(3000);
    encode(&ds, &entry, &data, &[], 5).await.unwrap();
    let rs = readers(&ds, &entry, Window { off: 0, len: 3000, total: 3000 }, &[]);
    let (mut pr, mut pw) = s3lite_rt::io::pipe(2);
    let prefer = vec![false; ds.len()];
    let writer = tokio::spawn(async move {
        let res = entry.decode_value(&ctx(), &mut pw, rs, &DecodeRequest { range: DecodeRange { offset: 0, length: 3000 }, plan: ReadPlan { total_length: 3000, prefer: &prefer } }).await;
        pw.finish(res.1.as_ref().map(|entry| std::io::Error::other(entry.to_string()))).await;
        res.0
    });
    let mut got = Vec::new();
    pr.read_to_end(&mut got).await.unwrap();
    assert_eq!(writer.await.unwrap(), 3000);
    assert_eq!(got, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_failure_reaches_the_pipe_reader_after_the_good_blocks() {
    use tokio::io::AsyncReadExt;
    let ds = drives().await;
    let entry = erasure();
    let data = payload(1000);
    encode(&ds, &entry, &data, &[], 5).await.unwrap();
    // three of six shards gone: below the four data shards, nothing can be reconstructed
    let rs = readers(&ds, &entry, Window { off: 0, len: 1000, total: 1000 }, &[0, 1, 2]);
    let (mut pr, mut pw) = s3lite_rt::io::pipe(2);
    let prefer = vec![false; ds.len()];
    let writer = tokio::spawn(async move {
        let res = entry.decode_value(&ctx(), &mut pw, rs, &DecodeRequest { range: DecodeRange { offset: 0, length: 1000 }, plan: ReadPlan { total_length: 1000, prefer: &prefer } }).await;
        pw.finish(res.1.as_ref().map(|entry| std::io::Error::other(entry.to_string()))).await;
    });
    let mut got = Vec::new();
    assert!(pr.read_to_end(&mut got).await.is_err(), "the decode error is delivered to the reader");
    writer.await.unwrap();
}
