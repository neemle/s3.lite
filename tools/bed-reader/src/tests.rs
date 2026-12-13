use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use serde_json::json;

use crate::msgpack::unpack;
use crate::record::{self, Found};
use crate::structure::{HASH_BYTES, collapse, generic, key_of, of_drive};
use crate::{dare, run};

// the few MessagePack forms an xl.meta of the tests needs
fn number(x: u32) -> Vec<u8> {
    [&[0xce][..], &x.to_be_bytes()].concat()
}

fn text(x: &str) -> Vec<u8> {
    [&[0xd9, x.len() as u8][..], x.as_bytes()].concat()
}

fn binary(x: &[u8]) -> Vec<u8> {
    [&[0xc4, x.len() as u8][..], x].concat()
}

fn map(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = [&[0xde][..], &(entries.len() as u16).to_be_bytes()].concat();
    for (key, value) in entries {
        out.extend(text(key));
        out.extend(value);
    }
    out
}

fn xl_meta(index: u32, shard: &[u8], size: u32, data_shards: u32) -> Vec<u8> {
    let system = map(&[("x-minio-internal-inline-data", binary(b"true"))]);
    let object = map(&[("EcM", number(data_shards)), ("EcIndex", number(index)), ("Size", number(size)), ("MetaSys", system)]);
    let version = map(&[("V2Obj", object)]);
    let block = [number(3), number(3), number(1), binary(b"\x97\x00\x00\x00\x01\x00\x01\x01"), binary(&version)].concat();
    let inline = map(&[("null", binary(&[&[b'h'; HASH_BYTES][..], shard].concat()))]);
    let mut out = b"XL2 \x01\x00\x03\x00".to_vec();
    out.extend([&[0xc6][..], &(block.len() as u32).to_be_bytes(), &block].concat());
    out.extend(number(0));
    out.push(1);
    out.extend(inline);
    out
}

/// a directory of the test's own, removed when it goes out of scope
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bed-reader-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a scratch directory");
        Scratch(path)
    }

    fn put(&self, relative: &str, content: &[u8]) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().expect("a parent")).expect("directories");
        fs::write(path, content).expect("a file");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn found(drives: &[PathBuf], relative: &str) -> Vec<u8> {
    match record::read(drives, relative).expect("readable drives") {
        Found::Record(record) => record.data,
        other => panic!("no record: {other:?}"),
    }
}

#[test]
fn a_record_is_put_together_from_the_data_shards() {
    let root = Scratch::new("shards");
    let mut drives = Vec::new();
    for (i, (index, shard)) in [(3, &b"parity"[..]), (2, b"def\0"), (1, b"abc")].into_iter().enumerate() {
        root.put(&format!("d{i}/.minio.sys/config/r/xl.meta"), &xl_meta(index, shard, 6, 2));
        drives.push(root.0.join(format!("d{i}")));
    }
    assert_eq!(found(&drives, "config/r"), b"abcdef");
    let report = record::report(&drives, "config/r", None).expect("a report");
    assert_eq!(report["hex"], "616263646566");
    assert_eq!(report["meta keys"], json!(["x-minio-internal-inline-data"]));
    assert_eq!(record::report(&drives, "config/absent", None), Ok(serde_json::Value::Null));
    assert!(record::read(&drives[..2], "config/r").is_err(), "a data shard is missing");
}

#[test]
fn a_drive_is_described_without_its_random_names() {
    let drive = Scratch::new("drive");
    drive.put(".minio.sys/config/r/xl.meta", &xl_meta(1, br#"{"b":1,"a":"x"}"#, 15, 1));
    drive.put(".minio.sys/format.json", b"{\"version\":\"1\"}\n");
    drive.put(".minio.sys/tmp/x/xl.meta", b"volatile");
    drive.put("bucket/bed-feature.bin", b"planted");
    let structure = of_drive(&drive.0).expect("a structure");
    let keys: Vec<&String> = structure.as_object().expect("an object").keys().collect();
    assert_eq!(keys, [".minio.sys/config/r/xl.meta", ".minio.sys/format.json"]);
    let record = &structure[".minio.sys/config/r/xl.meta"]["record"];
    assert_eq!(record["key order"], json!(["b", "a"]));
    assert_eq!(record["json"], json!({"b": "number", "a": "str"}));
    assert_eq!(structure[".minio.sys/format.json"]["newline"], true);
    drive.put("bucket/broken/xl.meta", b"XL2 \x01\x00\x03\x00\xc6");
    let structure = of_drive(&drive.0).expect("a structure");
    assert!(structure["bucket/broken/xl.meta"]["unreadable"].is_string());
    assert!(of_drive(&drive.0.join("absent")).is_err(), "a missing drive is an error, not an empty one");
}

#[test]
fn shapes_get_their_suffix_in_an_order_of_their_own() {
    let (one, two) = (json!({"a": 1}), json!({"b": 2}));
    let of = |shapes: Vec<serde_json::Value>| collapse(BTreeMap::from([("k".to_string(), shapes)]));
    assert_eq!(of(vec![two.clone(), one.clone(), two.clone()]), of(vec![one.clone(), two.clone()]));
    let both = of(vec![two.clone(), one.clone()]);
    assert_eq!((&both["k"], &both["k+"]), (&one, &two));
}

#[test]
fn the_digest_of_a_pending_upload_stays_and_a_temporary_access_key_goes() {
    let digest = "ab".repeat(32);
    let upload = format!(".minio.sys/multipart/{digest}/01234567-89ab-cdef-0123-456789abcdefx17/xl.meta");
    assert_eq!(key_of(&upload), format!(".minio.sys/multipart/{digest}/<uuid>/xl.meta"));
    let temporary = ".minio.sys/config/iam/sts/CB4L1JQ3MEGK7OVX2ZSJ/identity.json/xl.meta";
    assert_eq!(key_of(temporary), ".minio.sys/config/iam/sts/<key>/identity.json/xl.meta");
    assert_eq!(generic(&format!("x/{digest}/{}", "A".repeat(40))), "x/<hex>/<id>");
    assert_eq!(generic(&digest), digest, "the first part of a path stays");
}

fn package(key: &[u8; 32], number: u32, last: bool, plain: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 16];
    header[0] = 0x20;
    header[2..4].copy_from_slice(&((plain.len() - 1) as u16).to_le_bytes());
    header[4] = if last { 0x80 } else { 0 };
    let mut nonce: [u8; 12] = header[4..16].try_into().expect("12 bytes");
    for (byte, counter) in nonce[8..].iter_mut().zip(number.to_le_bytes()) {
        *byte ^= counter;
    }
    let cipher = Aes256Gcm::new_from_slice(key).expect("a key");
    let payload = Payload { msg: plain, aad: &header[..4] };
    let sealed = cipher.encrypt(&aes_gcm::Nonce::from(nonce), payload).expect("sealed");
    [&header[..], &sealed].concat()
}

#[test]
fn a_dare_stream_opens_only_whole_and_unchanged() {
    // made at run time: any key serves, and none is written down in the source
    let key: [u8; 32] = std::array::from_fn(|i| (std::process::id() as u8).wrapping_add(i as u8));
    let stream = [package(&key, 0, false, b"first "), package(&key, 1, true, b"second")].concat();
    assert_eq!(dare::stream(&key, &stream).expect("a stream"), b"first second");
    assert!(dare::stream(&key, &stream[..stream.len() - 1]).is_err(), "cut off");
    assert!(dare::stream(&key, &package(&key, 0, false, b"first ")).is_err(), "no final package");
    let mut changed = stream.clone();
    changed[20] ^= 1;
    assert!(dare::stream(&key, &changed).is_err(), "changed");
}

#[test]
fn a_cut_off_value_and_a_wrong_command_line_are_errors() {
    assert!(unpack(b"\xc4\x05ab").is_err());
    assert!(unpack(b"\xc1").is_err());
    assert!(run(&["record".to_string(), "config/r".to_string(), "-".to_string()]).is_err(), "no drive");
    assert!(run(&[]).is_err());
}
