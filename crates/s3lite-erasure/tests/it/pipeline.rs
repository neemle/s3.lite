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
    for d in &ds {
        d.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    }
    ds
}

fn writers(ds: &[Drive], e: &Erasure, total: i64, skip: &[usize]) -> Writers {
    ds.iter()
        .enumerate()
        .map(|(i, d)| {
            if skip.contains(&i) {
                return None;
            }
            Some(new_bitrot_writer(d.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: e.shard_file_size(total), algo: HIGHWAY_HASH256_S, shard_size: e.shard_size() }, shard_io()))
        })
        .collect()
}

async fn encode(ds: &[Drive], e: &Erasure, data: &[u8], skip: &[usize], quorum: i64) -> anyhow::Result<i64> {
    let total = data.len() as i64;
    let mut ws = writers(ds, e, total, skip);
    let mut source = std::io::Cursor::new(data.to_vec());
    let mut buffer = vec![0u8; BLOCK as usize];
    let res = e.encode_value(&ctx(), &mut source, EncodeSink { writers: &mut ws, quorum }, &mut buffer).await;
    close_bitrot_writers(&mut ws).await;
    res
}

fn readers(ds: &[Drive], e: &Erasure, off: i64, len: i64, total: i64, skip: &[usize]) -> Vec<Option<ReaderAtShared>> {
    let till = e.shard_file_offset(off, len, total);
    ds.iter()
        .enumerate()
        .map(|(i, d)| {
            if skip.contains(&i) {
                return None;
            }
            let r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: till, algo: HIGHWAY_HASH256_S, shard_size: e.shard_size() }, Vec::new());
            Some(Arc::new(tokio::sync::Mutex::new(r)))
        })
        .collect()
}

async fn decode(
    ds: &[Drive],
    e: &Erasure,
    off: i64,
    len: i64,
    total: i64,
    skip: &[usize],
) -> (Vec<u8>, Option<anyhow::Error>) {
    let rs = readers(ds, e, off, len, total, skip);
    let mut out: Vec<u8> = Vec::new();
    let prefer = vec![false; ds.len()];
    let (n, err) = e.decode_value(&ctx(), &mut out, rs.clone(), &DecodeRequest { range: DecodeRange { offset: off, length: len }, plan: ReadPlan { total_length: total, prefer: &prefer } }).await;
    assert!(
        err.is_some() || n as usize == out.len(),
        "the count matches what was written"
    );
    (out, err)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encode_writes_equal_shard_files_and_decode_returns_the_payload() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(1000);
    assert_eq!(encode(&ds, &e, &data, &[], 5).await.unwrap(), 1000);
    let want = (e.shard_file_size(1000) + 32 * ((e.shard_file_size(1000) + e.shard_size() - 1) / e.shard_size())) as u64;
    for d in &ds {
        assert_eq!(
            std::fs::metadata(d.path("bucket/obj/part.1")).unwrap().len(),
            want,
            "shard file incl. hashes"
        );
    }
    let (out, error) = decode(&ds, &e, 0, 1000, 1000, &[]).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(out, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_serves_arbitrary_windows() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(1000);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    for (off, len) in [
        (0i64, 1i64),
        (127, 2),
        (128, 128),
        (500, 333),
        (999, 1),
        (0, 1000),
        (130, 0),
    ] {
        let (out, error) = decode(&ds, &e, off, len, 1000, &[]).await;
        assert!(error.is_none(), "window {off}+{len}: {error:?}");
        assert_eq!(out, data[off as usize..(off + len) as usize], "window {off}+{len}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_survives_parity_many_lost_or_corrupted_shards() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(777);
    encode(&ds, &e, &data, &[], 5).await.unwrap();

    // two drives answer nothing
    let (out, error) = decode(&ds, &e, 0, 777, 777, &[0, 3]).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(out, data);

    // one drive is gone, another holds a flipped byte in its second block: bitrot demotes it, the payload is still
    // served from the other shards and the error asks the caller to heal (as the Go decoder does)
    let p = ds[1].path("bucket/obj/part.1");
    let mut raw = std::fs::read(&p).unwrap();
    raw[32 + e.shard_size() as usize + 32 + 2] ^= 0x10;
    std::fs::write(&p, raw).unwrap();
    let (out, error) = decode(&ds, &e, 0, 777, 777, &[5]).await;
    assert_eq!(out, data);
    assert!(s3lite_errkit::has(
        &error.expect("bitrot is reported for healing"),
        &s3lite_types::cmd::StorageError::FileCorrupt
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_with_too_few_shards_reports_an_error() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(500);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    let (_, error) = decode(&ds, &e, 0, 500, 500, &[0, 1, 2]).await;
    assert!(error.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encode_honours_the_write_quorum() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(300);
    assert_eq!(
        encode(&ds, &e, &data, &[4], 5).await.unwrap(),
        300,
        "one missing writer is within quorum 5 of 6"
    );
    let ds2 = drives().await;
    assert!(
        encode(&ds2, &e, &data, &[3, 4, 5], 4).await.is_err(),
        "3 missing writers lose quorum 4"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_rewrites_a_lost_shard_identically() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(900);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    let path = ds[2].path("bucket/obj/part.1");
    let original = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    let rs = readers(&ds, &e, 0, 900, 900, &[2]);
    let mut ws: Writers = (0..ds.len()).map(|_| None).collect();
    ws[2] = Some(new_bitrot_writer(ds[2].api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: e.shard_file_size(900), algo: HIGHWAY_HASH256_S, shard_size: e.shard_size() }, shard_io()));
    let prefer = vec![false; ds.len()];
    e.heal(&ctx(), &mut ws, rs, &ReadPlan { total_length: 900, prefer: &prefer }).await.unwrap();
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
    let e = erasure();
    assert_eq!(encode(&ds, &e, &[], &[], 5).await.unwrap(), 0);
    let (out, error) = decode(&ds, &e, 0, 0, 0, &[]).await;
    assert!(error.is_none() && out.is_empty());
}

/// Encodes `data` into in-memory streaming shard writers (the inline-data path).
async fn encode_to_memory(e: &Erasure, data: &[u8], n: usize) -> (Vec<Arc<std::sync::Mutex<Vec<u8>>>>, anyhow::Result<i64>) {
    let bufs: Vec<_> = (0..n).map(|_| Arc::new(std::sync::Mutex::new(Vec::new()))).collect();
    let mut ws: Writers =
        bufs.iter().map(|b| Some(new_streaming_bitrot_writer_buffer(b.clone(), HIGHWAY_HASH256_S, e.shard_size()))).collect();
    let mut source = std::io::Cursor::new(data.to_vec());
    let mut buffer = vec![0u8; BLOCK as usize];
    let res = e.encode_value(&ctx(), &mut source, EncodeSink { writers: &mut ws, quorum: 5 }, &mut buffer).await;
    close_bitrot_writers(&mut ws).await;
    (bufs, res)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_shard_writers_produce_the_bytes_of_the_drive_shard_files() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(1000);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    let (bufs, res) = encode_to_memory(&e, &data, ds.len()).await;
    assert_eq!(res.unwrap(), 1000);
    for (i, d) in ds.iter().enumerate() {
        let on_disk = std::fs::read(d.path("bucket/obj/part.1")).unwrap();
        assert_eq!(*bufs[i].lock().unwrap(), on_disk, "shard {i}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_into_a_blocking_std_sink_returns_the_payload() {
    let ds = drives().await;
    let e = erasure();
    let data = payload(777);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    let rs = readers(&ds, &e, 100, 500, 777, &[1]);
    let mut sink = s3lite_rt::io::BlockingWrite(Vec::<u8>::new());
    let prefer = vec![false; ds.len()];
    let (n, error) = e.decode_value(&ctx(), &mut sink, rs, &DecodeRequest { range: DecodeRange { offset: 100, length: 500 }, plan: ReadPlan { total_length: 777, prefer: &prefer } }).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(n, 500);
    assert_eq!(sink.0, &data[100..600]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decode_into_a_pipe_streams_while_the_reader_consumes() {
    use tokio::io::AsyncReadExt;
    let ds = drives().await;
    let e = erasure();
    let data = payload(3000);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    let rs = readers(&ds, &e, 0, 3000, 3000, &[]);
    let (mut pr, mut pw) = s3lite_rt::io::pipe(2);
    let prefer = vec![false; ds.len()];
    let writer = tokio::spawn(async move {
        let res = e.decode_value(&ctx(), &mut pw, rs, &DecodeRequest { range: DecodeRange { offset: 0, length: 3000 }, plan: ReadPlan { total_length: 3000, prefer: &prefer } }).await;
        pw.finish(res.1.as_ref().map(|e| std::io::Error::other(e.to_string()))).await;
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
    let e = erasure();
    let data = payload(1000);
    encode(&ds, &e, &data, &[], 5).await.unwrap();
    // three of six shards gone: below the four data shards, nothing can be reconstructed
    let rs = readers(&ds, &e, 0, 1000, 1000, &[0, 1, 2]);
    let (mut pr, mut pw) = s3lite_rt::io::pipe(2);
    let prefer = vec![false; ds.len()];
    let writer = tokio::spawn(async move {
        let res = e.decode_value(&ctx(), &mut pw, rs, &DecodeRequest { range: DecodeRange { offset: 0, length: 1000 }, plan: ReadPlan { total_length: 1000, prefer: &prefer } }).await;
        pw.finish(res.1.as_ref().map(|e| std::io::Error::other(e.to_string()))).await;
    });
    let mut got = Vec::new();
    assert!(pr.read_to_end(&mut got).await.is_err(), "the decode error is delivered to the reader");
    writer.await.unwrap();
}
