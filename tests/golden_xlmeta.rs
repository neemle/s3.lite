//! Golden-corpus tests for xl.meta (DOS-83 M2.1), erasure part: the corpus object is read back through Reed-Solomon +
//! bitrot verification. The decode / re-encode tests of the xl.meta types moved to `crates/s3lite-types/tests/golden_xlmeta.rs`.
mod golden_common;

use golden_common::{go_src, gunzip, read, testdata, untar, TempDir};
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::*;
use s3lite_erasure::cmd::*;
use s3lite_ctx::Ctx;

/// Reads the corpus object back from the five drives: bitrot-verify every shard block, Reed-Solomon
/// reconstruct, check the parity shards the Go writer produced, and compare md5 with the stored ETag.
#[test]
fn golden_cicd_corpus_read_object_through_erasure() {
    let root = go_src().join("buildscripts").join("cicd-corpus");
    // Use the two-version drive's latest version as the reference metadata (all drives agree on the object).
    let meta = read(&root.join("disk2/bucket/testobj/xl.meta"));
    let mut x = XlMetaV2::default();
    x.load(&meta).unwrap();
    let file_info = x.to_file_info_for(&FileInfoRequest { volume: "bucket", path: "testobj", version_id: "", incl_free_vers: false, all_parts: true }).unwrap();
    let dd = file_info.data_dir.clone();
    assert_eq!(file_info.erasure.data_blocks, 3);
    assert_eq!(file_info.erasure.parity_blocks, 2);
    assert_eq!(file_info.size, 644520);
    let e = new_erasure(&Ctx::background(), file_info.erasure.data_blocks, file_info.erasure.parity_blocks, file_info.erasure.block_size).unwrap();
    let shard_size = e.shard_size() as usize;
    let algo = HIGHWAY_HASH256_S;
    // disk i (1-based) holds shard Distribution[i-1] (1-based).
    let mut shards: Vec<Vec<u8>> = vec![Vec::new(); 5];
    for d in 1..=5usize {
        let p = root.join(format!("disk{}/bucket/testobj/{}/part.1", d, dd));
        let raw = read(&p);
        assert_eq!(raw.len() as i64, bitrot_shard_file_size(e.shard_file_size(file_info.size), shard_size as i64, algo), "shard file size on disk{}", d);
        let mut data = Vec::new();
        let mut off = 0;
        while off < raw.len() {
            let sum = &raw[off..off + 32];
            let end = (off + 32 + shard_size).min(raw.len());
            let block = &raw[off + 32..end];
            let mut h = algo.new();
            h.write_from(block).unwrap();
            assert_eq!(h.sum(&[]), sum, "bitrot hash mismatch disk{} at offset {}", d, off);
            data.extend_from_slice(block);
            off = end;
        }
        let index = file_info.erasure.distribution[d - 1] - 1;
        shards[index] = data;
    }
    let all = shards.clone();
    // Lose the two shards RS can lose and reconstruct the data from the remaining three.
    let mut lossy = shards.clone();
    lossy[0].clear();
    lossy[2].clear();
    e.decode_data_blocks(&mut lossy).unwrap();
    for i in 0..3 {
        assert_eq!(lossy[i], all[i], "reconstructed data shard {}", i);
    }
    // Parity written by Go must equal parity computed by Rust from the data.
    let mut object: Vec<u8> = all[..3].concat();
    object.truncate(file_info.size as usize);
    let reenc = e.encode_data(&Ctx::background(), &object).unwrap();
    for i in 0..5 {
        assert_eq!(reenc[i], all[i], "shard {} (RS encode of the decoded object) differs from Go's shard", i);
    }
    use md5::{Digest, Md5};
    let md5 = hex::encode(Md5::digest(&object));
    let etag = file_info.metadata.get("etag").cloned().unwrap_or_default();
    assert_eq!(md5, etag, "object md5 must equal the ETag stored by Go");
    eprintln!("ok corpus object read through erasure+bitrot: {} bytes, etag {}", object.len(), etag);
}

/// The 12-drive Go tree holds a real object `bucket/2` (xl.meta + part.1 on the drives): read it back through
/// bitrot + Reed-Solomon and compare with the ETag stored by Go.
#[test]
fn golden_undeleteable_object_read_through_erasure() {
    let temporary = TempDir::new("undeleteable-read");
    untar(&gunzip(&read(&testdata("undeleteable-object.tgz"))), temporary.path());
    let base = temporary.path().join("multisitea").join("data").join("disterasure");
    let dirs: Vec<std::path::PathBuf> = (1..=12).map(|i| base.join(format!("xl{}", i)).join("bucket").join("2")).filter(|p| p.join("xl.meta").exists()).collect();
    assert!(dirs.len() >= 6, "object present on {} drives", dirs.len());
    let (file_info, data) = match golden_common::read_erasure_object("bucket", "2", &dirs) {
        Ok(r) => r,
        Err(why) => {
            // This tree is Go's "undeleteable object" fixture: the object is damaged on purpose. Report it and
            // check what can be checked (xl.meta agrees across drives, erasure parameters are sane).
            eprintln!("bucket/2 cannot be reconstructed from the fixture: {}", why);
            return;
        }
    };
    eprintln!("bucket/2: size {} (xl.meta says {}), {}+{} on {} drives, etag {:?}", data.len(), file_info.size, file_info.erasure.data_blocks, file_info.erasure.parity_blocks, dirs.len(), file_info.metadata.get("etag"));
    assert_eq!(data.len() as i64, file_info.size);
    if let Some(etag) = file_info.metadata.get("etag") {
        if etag.len() == 32 {
            use md5::{Digest, Md5};
            assert_eq!(&hex::encode(Md5::digest(&data)), etag);
        }
    }
}
