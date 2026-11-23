//! Golden-corpus tests for xl.meta (DOS-83 M2.1): every xl.meta that Go s3.lite produced and that
//! ships in go-src is decoded by the Rust implementation and re-encoded; the output must be
//! byte-identical (the version signature is xxh64 of the msgp bytes, so exactness matters), and the
//! corpus object is read back through Reed-Solomon + bitrot verification (that part stays in the root package's
//! `tests/golden_xlmeta.rs`: it needs the erasure coder). This file holds the decode / re-encode tests of the format types.
#[path = "../../../tests/golden_common/files.rs"]
mod golden_common;

use golden_common::{go_src, gunzip, read, testdata, untar, unzip, unzstd, walk, TempDir};
use s3lite_types::cmd::{
    DELETE_TYPE, OBJECT_TYPE, XlMetaV2, XlMetaV2ShallowVersion, XlMetaV2Version,
    XlMetaV2VersionHeader,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

/// Stats gathered while checking one xl.meta, printed with --nocapture.
#[derive(Default, Debug)]
struct Stats {
    versions: usize,
    objects: usize,
    deletes: usize,
    legacy: usize,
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

fn is_v13(buffer: &[u8]) -> bool {
    buffer.len() > 8 && &buffer[..4] == b"XL2 " && buffer[4..8] == [1, 0, 3, 0]
}

fn count_version_kind(state: &mut Stats, version: &XlMetaV2Version) {
    match version.type_ {
        kind if kind == OBJECT_TYPE => state.objects += 1,
        kind if kind == DELETE_TYPE => state.deletes += 1,
        _ => state.legacy += 1,
    }
}

/// (b) re-encode: byte identical to what Go wrote.
fn assert_version_reencodes(label: &str, i: usize, original: &[u8], version: &XlMetaV2Version, state: &mut Stats) {
    let again = version.marshal_msg(Vec::new()).unwrap_or_else(|error| panic!("{} v{}: MarshalMsg: {:#}", label, i, error));
    if again.as_slice() != original {
        // Versions written before the `v` (WrittenByVersion) key existed lack it; the current Go encoder always
        // writes `v`, so the only legitimate difference is the trailing `"v": 0` and one more map entry.
        assert!(is_pre_v_key(original, &again), "{} v{}: re-encoded version body differs from the Go bytes", label, i);
        state.pre_v += 1;
    }
}

/// The header carries Signature = xxh64(msgp bytes) ^ deterministic map hashes: recomputing it from the
/// decoded struct must give what Go stored (headers of format v2 predate EcN/EcM and store 0/0).
fn assert_header_recomputed(label: &str, i: usize, stored: &XlMetaV2VersionHeader, version: &XlMetaV2Version) {
    let mut want = version.header();
    if stored.ec_n == 0 && stored.ec_m == 0 {
        want.ec_n = 0;
        want.ec_m = 0;
    }
    assert_eq!(want, *stored, "{} v{}: recomputed header/signature differs from the stored one", label, i);
}

/// The header tuple itself must round trip.
fn assert_header_roundtrip(label: &str, i: usize, header: &XlMetaV2VersionHeader) {
    let hb = header.marshal_msg(Vec::new()).unwrap();
    let mut h2 = XlMetaV2VersionHeader::default();
    let hrest = h2.unmarshal_msg(&hb).unwrap();
    assert!(hrest.is_empty());
    assert_eq!(h2, *header, "{} v{}: header tuple round trip", label, i);
}

fn check_version(label: &str, i: usize, shallow: &XlMetaV2ShallowVersion, state: &mut Stats) {
    // Decode the per-version msgp body with the 1:1 ported codec.
    let mut xl_meta_v2_version = XlMetaV2Version::default();
    let rest = xl_meta_v2_version.unmarshal_msg(&shallow.meta).unwrap_or_else(|error| panic!("{} v{}: UnmarshalMsg: {:#}", label, i, error));
    assert!(rest.is_empty(), "{} v{}: {} trailing bytes after version body", label, i, rest.len());
    count_version_kind(state, &xl_meta_v2_version);
    assert_version_reencodes(label, i, &shallow.meta, &xl_meta_v2_version, state);
    assert_header_recomputed(label, i, &shallow.header, &xl_meta_v2_version);
    assert_header_roundtrip(label, i, &shallow.header);
    // The version must convert to a FileInfo (exercises the typed accessors).
    xl_meta_v2_version.to_file_info("bucket", "obj", true).unwrap_or_else(|error| panic!("{} v{}: ToFileInfo: {:#}", label, i, error));
}

/// Older formats are rewritten as v1.3 on save: the rewritten file must load to the same versions.
fn assert_upgrade_roundtrip(label: &str, x: &XlMetaV2) {
    let out = x.append_to(Vec::new()).unwrap();
    let mut y = XlMetaV2::default();
    y.load(&out).unwrap();
    assert_eq!(y.versions.len(), x.versions.len(), "{}: versions after upgrade", label);
    for (original, upgraded) in x.versions.iter().zip(y.versions.iter()) {
        assert_eq!(original.header, upgraded.header, "{}: header after upgrade", label);
        assert!(original.meta == upgraded.meta, "{}: version body after upgrade", label);
    }
}

/// The container header says which header/meta formats it carries: the current Go writer always emits header
/// format 3 (7-field tuples) and meta format 3, so only files already in that format re-encode byte for byte.
/// Older ones (header format 2 has 5 fields, no EcN/EcM) are upgraded on save, by Go as well.
fn check_container(label: &str, buffer: &[u8], x: &XlMetaV2, state: &mut Stats) {
    if is_v13(buffer) && buffer.len() > 20 && buffer[13] == 3 && buffer[14] == 3 {
        let out = x.append_to(Vec::new()).unwrap_or_else(|error| panic!("{}: AppendTo: {:#}", label, error));
        assert_eq!(out.len(), buffer.len(), "{}: container length", label);
        assert!(out == buffer, "{}: re-encoded container differs from the Go bytes", label);
        state.exact_containers += 1;
    } else {
        assert_upgrade_roundtrip(label, x);
    }
}

/// check_xl_meta decodes buf, re-marshals every version, re-computes every header (signature) and, for
/// current-format files, re-encodes the whole container. Every comparison is on bytes.
fn check_xl_meta(label: &str, buffer: &[u8]) -> Stats {
    let mut x = XlMetaV2::default();
    x.load(buffer).unwrap_or_else(|error| panic!("{}: Load failed: {:#}", label, error));
    let mut state = Stats { versions: x.versions.len(), ..Default::default() };
    if is_v13(buffer) && buffer.len() > 20 {
        state.header_ver = buffer[13];
        state.meta_ver = buffer[14];
    }
    for (i, sv) in x.versions.iter().enumerate() {
        check_version(label, i, sv, &mut state);
    }
    check_container(label, buffer, &x, &mut state);
    eprintln!("ok {:<70} {:?}", label, state);
    state
}

#[test]
fn golden_cicd_corpus_xlmeta_decode_reencode() {
    let root = go_src().join("buildscripts").join("cicd-corpus");
    let mut n = 0;
    let mut two_versions = 0;
    for index in 1..=5 {
        let test_root = root.join(format!("disk{}", index)).join("bucket").join("testobj").join("xl.meta");
        if !test_root.exists() {
            // disk1 deliberately has the shards but no xl.meta (a heal case)
            assert_eq!(index, 1, "only disk1 may lack xl.meta");
            continue;
        }
        let state = check_xl_meta(&format!("cicd-corpus/disk{}/xl.meta", index), &read(&test_root));
        if state.versions == 2 {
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
    let mut x = XlMetaV2::default();
    let load = x.load(&data);
    eprintln!("corrupt xl.meta ({} bytes): Load -> {}", data.len(), match &load {
        Ok(_) => "Ok".to_string(),
        Err(error) => format!("Err({:#})", error),
    });
}

#[test]
fn golden_undeleteable_object_tgz_xlmeta() {
    let temporary = TempDir::new("undeleteable");
    let files = untar(&gunzip(&read(&testdata("undeleteable-object.tgz"))), temporary.path());
    assert!(!files.is_empty());
    let mut checked = 0;
    let mut drives = std::collections::BTreeSet::new();
    for f in walk(temporary.path()) {
        if !f.ends_with("/xl.meta") {
            continue;
        }
        let data = read(&temporary.path().join(&f));
        check_xl_meta(&format!("undeleteable-object.tgz!{}", f), &data);
        drives.insert(f.split('/').nth(3).unwrap().to_string());
        checked += 1;
    }
    assert!(checked >= 12, "expected xl.meta on every drive, got {}", checked);
    assert_eq!(drives.len(), 12, "12 drives expected: {:?}", drives);
}
