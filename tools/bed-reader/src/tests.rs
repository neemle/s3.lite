use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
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

fn object(index: u32, size: u32, data_shards: u32, more: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let system = map(&[("x-minio-internal-inline-data", binary(b"true"))]);
    let mut fields = vec![("EcM", number(data_shards)), ("EcIndex", number(index)), ("Size", number(size))];
    if !more.iter().any(|(name, _)| *name == "MetaSys") {
        fields.push(("MetaSys", system));
    }
    fields.extend_from_slice(more);
    map(&fields)
}

/// an xl.meta of one version: the header version and the version header of the block, the object, the inline data
fn xl_of(header_version: Vec<u8>, object: Vec<u8>, inline: Vec<u8>) -> Vec<u8> {
    let version = map(&[("V2Obj", object)]);
    let block = [header_version, number(3), number(1), binary(b"\x97\x00\x00\x00\x01\x00\x01\x01"), binary(&version)];
    let block = block.concat();
    let mut out = b"XL2 \x01\x00\x03\x00".to_vec();
    out.extend([&[0xc6][..], &(block.len() as u32).to_be_bytes(), &block].concat());
    out.extend(number(0));
    out.push(1);
    out.extend(inline);
    out
}

/// the inline data of a shard behind its bitrot hash
fn hashed(shard: &[u8]) -> Vec<u8> {
    map(&[("null", binary(&[&[b'h'; HASH_BYTES][..], shard].concat()))])
}

fn xl_meta(index: u32, shard: &[u8], size: u32, data_shards: u32) -> Vec<u8> {
    xl_of(number(3), object(index, size, data_shards, &[]), hashed(shard))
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

// --- malformed input is refused, not read as something else ------------------------------------------------------------

/// the stored record of one drive, or why it is refused
fn stored(name: &str, xl: &[u8]) -> Result<Found, String> {
    let root = Scratch::new(name);
    root.put("d/.minio.sys/config/r/xl.meta", xl);
    record::read(&[root.0.join("d")], "config/r")
}

/// the structure of one stored record
fn described(name: &str, xl: &[u8]) -> serde_json::Value {
    let root = Scratch::new(name);
    root.put(".minio.sys/config/r/xl.meta", xl);
    of_drive(&root.0).expect("a structure")[".minio.sys/config/r/xl.meta"].clone()
}

fn with_fields(more: &[(&str, Vec<u8>)]) -> Vec<u8> {
    xl_of(number(3), object(1, 3, 1, more), hashed(b"abc"))
}

#[test]
fn a_shard_or_a_block_of_the_wrong_type_is_refused() {
    let shard = [&[b'h'; HASH_BYTES][..], b"abc"].concat();
    let as_text = map(&[("null", [&[0xd9, shard.len() as u8][..], &shard].concat())]);
    let xl = xl_of(number(3), object(1, 3, 1, &[]), as_text);
    assert!(stored("str-shard", &xl).is_err(), "a shard written as a string");
    assert!(described("str-shard-shape", &xl)["unreadable"].is_string());
    let list = xl_of(number(3), object(1, 3, 1, &[]), vec![0x90]);
    assert!(stored("inline-list", &list).is_err(), "inline data that is no map");
    let mut other = xl_meta(1, b"abc", 3, 1);
    other[8] = 0xdb; // the same length, as a string
    assert!(stored("str-block", &other).is_err(), "a block of versions written as a string");
}

#[test]
fn a_record_shorter_than_it_says_is_refused() {
    assert!(stored("short-data", &xl_meta(1, b"abc", 10, 1)).is_err(), "less data than the size");
    let cut = map(&[("null", binary(b"abc"))]);
    let xl = xl_of(number(3), object(1, 0, 1, &[]), cut);
    assert!(stored("short-hash", &xl).is_err(), "less than a bitrot hash");
}

#[test]
fn a_field_written_twice_is_refused() {
    assert!(unpack(b"\x82\xa1a\x01\xa1a\x02").is_err());
    let twice = with_fields(&[("EcIndex", number(2))]);
    assert!(stored("twice", &twice).is_err());
}

#[test]
fn metadata_of_the_wrong_type_is_refused() {
    let list = [&[0x91][..], &text("unexpected")].concat();
    for (name, map_name) in [("sys", "MetaSys"), ("usr", "MetaUsr")] {
        let xl = with_fields(&[(map_name, list.clone())]);
        assert!(stored(name, &xl).is_err(), "{map_name} as a list");
        assert!(described(&format!("{name}-shape"), &xl)["unreadable"].is_string(), "{map_name} as a list");
    }
    let sys = with_fields(&[("MetaSys", map(&[("k", text("v"))]))]);
    assert!(stored("sys-value", &sys).is_err(), "a system value written as a string");
    let usr = with_fields(&[("MetaUsr", map(&[("k", binary(b"v"))]))]);
    assert!(stored("usr-value", &usr).is_err(), "a user value written as bytes");
    let nil = with_fields(&[("MetaSys", map(&[("k", vec![0xc0])])), ("MetaUsr", vec![0xc0])]);
    assert!(stored("nil", &nil).is_ok(), "an unset map or system value is written as nothing");
}

#[test]
fn a_version_field_of_the_wrong_type_is_refused() {
    let xl = xl_of(text("3"), object(1, 3, 1, &[]), hashed(b"abc"));
    assert!(described("header-version", &xl)["unreadable"].is_string());
}

#[test]
fn bytes_that_are_not_text_are_never_read_as_text() {
    let data = b"{\"x\":\"\xff\"}";
    let xl = xl_meta(1, data, data.len() as u32, 1);
    let root = Scratch::new("not-text");
    root.put("d/.minio.sys/config/r/xl.meta", &xl);
    let report = record::report(&[root.0.join("d")], "config/r", None).expect("a report");
    assert!(report["text"].is_null(), "no text: {report}");
    assert_eq!(report["hex"], "7b2278223a22ff227d");
    let key = [&[0xde, 0, 1, 0xa1, 0xff][..], &text("v")].concat();
    assert!(stored("key-bytes", &with_fields(&[("MetaUsr", key)])).is_err(), "a name that is not UTF-8");
}

#[cfg(unix)]
#[test]
fn a_file_name_that_is_not_utf8_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let drive = Scratch::new("name");
    drive.put("bucket/a", b"1");
    fs::write(drive.0.join("bucket").join(std::ffi::OsStr::from_bytes(b"b\xff")), b"2").expect("a file");
    assert!(of_drive(&drive.0).is_err());
}

#[test]
fn a_headed_document_that_cannot_be_read_is_refused() {
    let drive = Scratch::new("headed");
    drive.put("bucket/x.meta", b"\x01\x00\x01\x00\x82\xa1a\x01\xa1a\x02");
    assert!(of_drive(&drive.0).is_err());
}

#[test]
fn a_value_nested_too_deep_is_an_error() {
    // a stack of its own that holds a thousand levels: a reader without a limit fails the assertion, and does not abort
    // the other tests with it
    let roomy = std::thread::Builder::new().stack_size(256 << 20).spawn(|| {
        let nested = |depth: usize| [vec![0x91; depth], vec![0xc0]].concat();
        assert!(unpack(&nested(32)).is_ok());
        assert!(unpack(&nested(1_000)).is_err());
        assert!(unpack(&nested(1_000_000)).is_err());
    });
    roomy.expect("a thread").join().expect("the reader stops at its limit");
}

#[test]
fn an_unknown_cipher_of_a_dare_package_is_refused() {
    let key: [u8; 32] = std::array::from_fn(|i| (std::process::id() as u8).wrapping_add(i as u8));
    assert_eq!(dare::stream(&key, &chacha_package(&key, 1, b"plain")).expect("the second cipher"), b"plain");
    assert!(dare::stream(&key, &chacha_package(&key, 2, b"plain")).is_err());
}

/// a last package sealed with ChaCha20-Poly1305 under the cipher id `id`
fn chacha_package(key: &[u8; 32], id: u8, plain: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 16];
    header[0] = 0x20;
    header[1] = id;
    header[2..4].copy_from_slice(&((plain.len() - 1) as u16).to_le_bytes());
    header[4] = 0x80;
    let nonce: [u8; 12] = header[4..16].try_into().expect("12 bytes");
    let cipher = ChaCha20Poly1305::new_from_slice(key).expect("a key");
    let payload = Payload { msg: plain, aad: &header[..4] };
    let sealed = cipher.encrypt(&chacha20poly1305::Nonce::from(nonce), payload).expect("sealed");
    [&header[..], &sealed].concat()
}

#[test]
fn two_sealing_entries_of_one_name_are_refused() {
    let name = "x-minio-internal-server-side-encryption-s3-kms-sealed-key";
    let meta = BTreeMap::from([(name.to_string(), b"AA==".to_vec()), (name.to_uppercase(), b"AA==".to_vec())]);
    let record = record::Record { data: Vec::new(), keys: Vec::new(), meta };
    let refused = dare::unseal(&record, "config/r", "k:AA==").expect_err("two entries");
    assert!(refused.contains("two sealing entries"), "{refused}");
}

#[test]
fn one_shard_of_several_need_not_read_as_a_whole_record() {
    // the first of two data shards of a headed document: the header, then a map that is cut off
    let shard = b"\x01\x00\x01\x00\x82\xa1a\x01";
    let part = xl_of(number(3), object(1, 16, 2, &[]), hashed(shard));
    let described_part = described("part", &part);
    assert_eq!(described_part["record"], json!({"opaque": "len>0", "first byte": "-"}), "{described_part}");
    let whole = xl_of(number(3), object(1, 8, 1, &[]), hashed(shard));
    assert!(described("whole", &whole)["unreadable"].is_string(), "the whole record on one drive is cut off");
}
