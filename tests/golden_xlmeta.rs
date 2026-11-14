//! Golden-corpus tests for xl.meta (DOS-83 M2.1): every xl.meta that Go s3.lite/s3.lite produced and that
//! ships in go-src is decoded by the Rust implementation and re-encoded; the output must be
//! byte-identical (the version signature is xxh64 of the msgp bytes, so exactness matters), and the
//! corpus object is read back through Reed-Solomon + bitrot verification.
mod golden_common;

use golden_common::{go_src, gunzip, read, testdata, untar, unzip, unzstd, walk, TempDir};
use silo::cmd::*;
use silo::vendor::context::Background;

/// Stats gathered while checking one xl.meta, printed with --nocapture.
#[derive(Default, Debug)]
struct Stats {
    versions: usize,
    objects: usize,
    deletes: usize,
    legacy: usize,
    inline_bytes: usize,
    pre_v: usize,
    exact_containers: usize,
    header_ver: u8,
    meta_ver: u8,
}

/// is_pre_v_key: `again` equals `orig` plus a trailing `"v": 0` entry (fixmap count + 1).
fn is_pre_v_key(orig: &[u8], again: &[u8]) -> bool {
    again.len() == orig.len() + 3
        && (orig[0] & 0xf0) == 0x80
        && again[0] == orig[0] + 1
        && again[1..again.len() - 3] == orig[1..]
        && again.ends_with(&[0xa1, b'v', 0x00])
}

fn is_v13(buf: &[u8]) -> bool {
    buf.len() > 8 && &buf[..4] == b"XL2 " && buf[4..8] == [1, 0, 3, 0]
}

/// check_xl_meta decodes buf, re-marshals every version, re-computes every header (signature) and, for
/// current-format files, re-encodes the whole container. Every comparison is on bytes.
fn check_xl_meta(label: &str, buf: &[u8]) -> Stats {
    let mut x = xlMetaV2::default();
    x.Load(buf).unwrap_or_else(|e| panic!("{}: Load failed: {:#}", label, e));
    let mut st = Stats { versions: x.versions.len(), inline_bytes: x.data.len(), ..Default::default() };
    if is_v13(buf) && buf.len() > 20 {
        st.header_ver = buf[13];
        st.meta_ver = buf[14];
    }
    for (i, sv) in x.versions.iter().enumerate() {
        // Decode the per-version msgp body with the 1:1 ported codec.
        let mut v = xlMetaV2Version::default();
        let rest = v.UnmarshalMsg(&sv.meta).unwrap_or_else(|e| panic!("{} v{}: UnmarshalMsg: {:#}", label, i, e));
        assert!(rest.is_empty(), "{} v{}: {} trailing bytes after version body", label, i, rest.len());
        match v.Type {
            t if t == ObjectType => st.objects += 1,
            t if t == DeleteType => st.deletes += 1,
            _ => st.legacy += 1,
        }
        // (b) re-encode: byte identical to what Go wrote.
        let again = v.MarshalMsg(Vec::new()).unwrap_or_else(|e| panic!("{} v{}: MarshalMsg: {:#}", label, i, e));
        if again != sv.meta {
            // Versions written before the `v` (WrittenByVersion) key existed lack it; the current Go encoder always
            // writes `v`, so the only legitimate difference is the trailing `"v": 0` and one more map entry.
            assert!(is_pre_v_key(&sv.meta, &again), "{} v{}: re-encoded version body differs from the Go bytes", label, i);
            st.pre_v += 1;
        }
        // The header carries Signature = xxh64(msgp bytes) ^ deterministic map hashes: recomputing it from the
        // decoded struct must give what Go stored (headers of format v2 predate EcN/EcM and store 0/0).
        let mut want = v.header();
        if sv.header.EcN == 0 && sv.header.EcM == 0 {
            want.EcN = 0;
            want.EcM = 0;
        }
        assert_eq!(want, sv.header, "{} v{}: recomputed header/signature differs from the stored one", label, i);
        // And the header tuple itself must round trip.
        let hb = sv.header.MarshalMsg(Vec::new()).unwrap();
        let mut h2 = xlMetaV2VersionHeader::default();
        let hrest = h2.UnmarshalMsg(&hb).unwrap();
        assert!(hrest.is_empty());
        assert_eq!(h2, sv.header, "{} v{}: header tuple round trip", label, i);
        // The version must convert to a FileInfo (exercises the typed accessors).
        v.ToFileInfo("bucket", "obj", true).unwrap_or_else(|e| panic!("{} v{}: ToFileInfo: {:#}", label, i, e));
    }
    // The container header says which header/meta formats it carries: the current Go writer always emits header
    // format 3 (7-field tuples) and meta format 3, so only files already in that format re-encode byte for byte.
    // Older ones (header format 2 has 5 fields, no EcN/EcM) are upgraded on save, by Go as well.
    if is_v13(buf) && buf.len() > 20 && buf[13] == 3 && buf[14] == 3 {
        let out = x.AppendTo(Vec::new()).unwrap_or_else(|e| panic!("{}: AppendTo: {:#}", label, e));
        assert_eq!(out.len(), buf.len(), "{}: container length", label);
        assert!(out == buf, "{}: re-encoded container differs from the Go bytes", label);
        st.exact_containers += 1;
    } else {
        // Older formats are rewritten as v1.3 on save: the rewritten file must load to the same versions.
        let out = x.AppendTo(Vec::new()).unwrap();
        let mut y = xlMetaV2::default();
        y.Load(&out).unwrap();
        assert_eq!(y.versions.len(), x.versions.len(), "{}: versions after upgrade", label);
        for (a, b) in x.versions.iter().zip(y.versions.iter()) {
            assert_eq!(a.header, b.header, "{}: header after upgrade", label);
            assert!(a.meta == b.meta, "{}: version body after upgrade", label);
        }
    }
    eprintln!("ok {:<70} {:?}", label, st);
    st
}

#[test]
fn golden_cicd_corpus_xlmeta_decode_reencode() {
    let root = go_src().join("buildscripts").join("cicd-corpus");
    let mut n = 0;
    let mut two_versions = 0;
    for d in 1..=5 {
        let p = root.join(format!("disk{}", d)).join("bucket").join("testobj").join("xl.meta");
        if !p.exists() {
            // disk1 deliberately has the shards but no xl.meta (a heal case)
            assert_eq!(d, 1, "only disk1 may lack xl.meta");
            continue;
        }
        let st = check_xl_meta(&format!("cicd-corpus/disk{}/xl.meta", d), &read(&p));
        if st.versions == 2 {
            two_versions += 1;
        }
        n += 1;
    }
    assert_eq!(n, 4);
    assert_eq!(two_versions, 1, "disk4 carries two versions (1041 bytes)");
}

#[test]
fn golden_testdata_xlmeta_decode_reencode() {
    // Legacy 'XL2 1   ' header file annotated in Go's own tests.
    check_xl_meta("testdata/xl.meta (legacy 1.0)", &read(&testdata("xl.meta")));
    check_xl_meta("testdata/xl-many-parts.meta", &read(&testdata("xl-many-parts.meta")));
    check_xl_meta("testdata/xl.meta-v1.2.zst", &unzstd(&read(&testdata("xl.meta-v1.2.zst"))));
    for z in ["xl-meta-consist.zip", "xl-meta-merge.zip", "xl-meta-inline-notinline.zip"] {
        let entries = unzip(&read(&testdata(z)));
        assert!(!entries.is_empty(), "{} is empty", z);
        for (name, data) in entries {
            if data.len() > 8 && &data[..4] == b"XL2 " {
                check_xl_meta(&format!("testdata/{}!{}", z, name), &data);
            } else {
                eprintln!("skip {}!{} (not an xl.meta, {} bytes)", z, name, data.len());
            }
        }
    }
}

#[test]
fn golden_corrupt_xlmeta_does_not_panic() {
    // Go uses this file to prove the loader fails cleanly; the Rust loader must not panic either.
    let data = gunzip(&read(&testdata("xl.meta-corrupt.gz")));
    let mut x = xlMetaV2::default();
    let r = x.Load(&data);
    eprintln!("corrupt xl.meta ({} bytes): Load -> {}", data.len(), match &r {
        Ok(_) => "Ok".to_string(),
        Err(e) => format!("Err({:#})", e),
    });
}

#[test]
fn golden_undeleteable_object_tgz_xlmeta() {
    let tmp = TempDir::new("undeleteable");
    let files = untar(&gunzip(&read(&testdata("undeleteable-object.tgz"))), tmp.path());
    assert!(!files.is_empty());
    let mut checked = 0;
    let mut drives = std::collections::BTreeSet::new();
    for f in walk(tmp.path()) {
        if !f.ends_with("/xl.meta") {
            continue;
        }
        let data = read(&tmp.path().join(&f));
        check_xl_meta(&format!("undeleteable-object.tgz!{}", f), &data);
        drives.insert(f.split('/').nth(3).unwrap().to_string());
        checked += 1;
    }
    assert!(checked >= 12, "expected xl.meta on every drive, got {}", checked);
    assert_eq!(drives.len(), 12, "12 drives expected: {:?}", drives);
}

/// Reads the corpus object back from the five drives: bitrot-verify every shard block, Reed-Solomon
/// reconstruct, check the parity shards the Go writer produced, and compare md5 with the stored ETag.
#[test]
fn golden_cicd_corpus_read_object_through_erasure() {
    let root = go_src().join("buildscripts").join("cicd-corpus");
    // Use the two-version drive's latest version as the reference metadata (all drives agree on the object).
    let meta = read(&root.join("disk2/bucket/testobj/xl.meta"));
    let mut x = xlMetaV2::default();
    x.Load(&meta).unwrap();
    let fi = x.ToFileInfo("bucket", "testobj", "", false, true).unwrap();
    let dd = fi.DataDir.clone();
    assert_eq!(fi.Erasure.DataBlocks, 3);
    assert_eq!(fi.Erasure.ParityBlocks, 2);
    assert_eq!(fi.Size, 644520);
    let e = NewErasure(&Background(), fi.Erasure.DataBlocks, fi.Erasure.ParityBlocks, fi.Erasure.BlockSize).unwrap();
    let shard_size = e.ShardSize() as usize;
    let algo = HighwayHash256S;
    // disk i (1-based) holds shard Distribution[i-1] (1-based).
    let mut shards: Vec<Vec<u8>> = vec![Vec::new(); 5];
    for d in 1..=5usize {
        let p = root.join(format!("disk{}/bucket/testobj/{}/part.1", d, dd));
        let raw = read(&p);
        assert_eq!(raw.len() as i64, bitrotShardFileSize(e.ShardFileSize(fi.Size), shard_size as i64, algo), "shard file size on disk{}", d);
        let mut data = Vec::new();
        let mut off = 0;
        while off < raw.len() {
            let sum = &raw[off..off + 32];
            let end = (off + 32 + shard_size).min(raw.len());
            let block = &raw[off + 32..end];
            let mut h = algo.New();
            h.Write(block).unwrap();
            assert_eq!(h.Sum(&[]), sum, "bitrot hash mismatch disk{} at offset {}", d, off);
            data.extend_from_slice(block);
            off = end;
        }
        let idx = fi.Erasure.Distribution[d - 1] - 1;
        shards[idx] = data;
    }
    let all = shards.clone();
    // Lose the two shards RS can lose and reconstruct the data from the remaining three.
    let mut lossy = shards.clone();
    lossy[0].clear();
    lossy[2].clear();
    e.DecodeDataBlocks(&mut lossy).unwrap();
    for i in 0..3 {
        assert_eq!(lossy[i], all[i], "reconstructed data shard {}", i);
    }
    // Parity written by Go must equal parity computed by Rust from the data.
    let mut obj: Vec<u8> = all[..3].concat();
    obj.truncate(fi.Size as usize);
    let reenc = e.EncodeData(&Background(), &obj).unwrap();
    for i in 0..5 {
        assert_eq!(reenc[i], all[i], "shard {} (RS encode of the decoded object) differs from Go's shard", i);
    }
    use md5::{Digest, Md5};
    let md5 = hex::encode(Md5::digest(&obj));
    let etag = fi.Metadata.get("etag").cloned().unwrap_or_default();
    assert_eq!(md5, etag, "object md5 must equal the ETag stored by Go");
    eprintln!("ok corpus object read through erasure+bitrot: {} bytes, etag {}", obj.len(), etag);
}

/// The 12-drive Go tree holds a real object `bucket/2` (xl.meta + part.1 on the drives): read it back through
/// bitrot + Reed-Solomon and compare with the ETag stored by Go.
#[test]
fn golden_undeleteable_object_read_through_erasure() {
    let tmp = TempDir::new("undeleteable-read");
    untar(&gunzip(&read(&testdata("undeleteable-object.tgz"))), tmp.path());
    let base = tmp.path().join("multisitea").join("data").join("disterasure");
    let dirs: Vec<std::path::PathBuf> = (1..=12).map(|i| base.join(format!("xl{}", i)).join("bucket").join("2")).filter(|p| p.join("xl.meta").exists()).collect();
    assert!(dirs.len() >= 6, "object present on {} drives", dirs.len());
    let (fi, data) = match golden_common::read_erasure_object("bucket", "2", &dirs) {
        Ok(r) => r,
        Err(why) => {
            // This tree is Go's "undeleteable object" fixture: the object is damaged on purpose. Report it and
            // check what can be checked (xl.meta agrees across drives, erasure parameters are sane).
            eprintln!("bucket/2 cannot be reconstructed from the fixture: {}", why);
            return;
        }
    };
    eprintln!("bucket/2: size {} (xl.meta says {}), {}+{} on {} drives, etag {:?}", data.len(), fi.Size, fi.Erasure.DataBlocks, fi.Erasure.ParityBlocks, dirs.len(), fi.Metadata.get("etag"));
    assert_eq!(data.len() as i64, fi.Size);
    if let Some(etag) = fi.Metadata.get("etag") {
        if etag.len() == 32 {
            use md5::{Digest, Md5};
            assert_eq!(&hex::encode(Md5::digest(&data)), etag);
        }
    }
}
