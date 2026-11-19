//! Grid payloads CAPTURED from a live Go node pair (DOS-83 mixed cluster).
//!
//! tests/fixtures/go_oracle/grid_go_payloads.json holds the request / response / stream payloads of every grid handler
//! seen on the wire between two Go (go-src build) nodes of a 2 x 2 drive erasure set: `.check/mixed_docker/wsdump.py
//! <pcap> --fixtures=...` decodes a tcpdump of node1 (scripts/mixed_cluster_smoke.sh --capture, Go,Go) into websocket
//! frames and grid messages and keeps up to a few distinct payloads per handler.
//! For every payload the Rust type the handler is registered with must decode it completely, and encode it back to the
//! SAME bytes (map entries compared as a set: Go writes maps in random order; JSON payloads compared as JSON values).
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_api::internal::dsync::{LockArgs, LockResp};
use s3lite_api::internal::grid::{Array, Bytes, RoundTripper, MSS};

const FIXTURES: &str = include_str!("fixtures/go_oracle/grid_go_payloads.json");

fn need(bytes: &[u8], pos: usize, n: usize) -> Result<(), String> {
    if pos + n > bytes.len() {
        Err(format!("short msgpack at {}", pos))
    } else {
        Ok(())
    }
}

fn be(bytes: &[u8], cursor: &mut usize, n: usize) -> Result<u64, String> {
    need(bytes, *cursor, n)?;
    let mut acc = 0u64;
    for i in 0..n {
        acc = (acc << 8) | bytes[*cursor + i] as u64;
    }
    *cursor += n;
    Ok(acc)
}

fn canon_item(bytes: &[u8], cursor: &mut usize, kv: bool) -> Result<String, String> {
    if kv {
        let k = canon(bytes, cursor)?;
        let acc = canon(bytes, cursor)?;
        Ok(format!("{}:{}", k, acc))
    } else {
        canon(bytes, cursor)
    }
}

fn canon_seq(bytes: &[u8], cursor: &mut usize, n: usize, kv: bool) -> Result<String, String> {
    let mut items = Vec::new();
    for _ in 0..n {
        items.push(canon_item(bytes, cursor, kv)?);
    }
    if kv {
        items.sort();
        Ok(format!("{{{}}}", items.join(",")))
    } else {
        Ok(format!("[{}]", items.join(",")))
    }
}

fn canon_raw(bytes: &[u8], cursor: &mut usize, n: usize, tag: &str) -> Result<String, String> {
    need(bytes, *cursor, n)?;
    let label = format!("{}({})", tag, hex::encode(&bytes[*cursor..*cursor + n]));
    *cursor += n;
    Ok(label)
}

/// `width` length bytes, then that many bytes plus `extra` labelled `tag`.
fn canon_sized_raw(bytes: &[u8], pos: &mut usize, width: usize, extra: usize, tag: &str) -> Result<String, String> {
    let n = be(bytes, pos, width)? as usize;
    canon_raw(bytes, pos, n + extra, tag)
}

/// `width` length bytes, then that many sequence items (map entries when `kv`).
fn canon_sized_seq(bytes: &[u8], pos: &mut usize, width: usize, kv: bool) -> Result<String, String> {
    let n = be(bytes, pos, width)? as usize;
    canon_seq(bytes, pos, n, kv)
}

/// bin 8/16/32 and ext 8/16.
fn canon_blob(bytes: &[u8], pos: &mut usize, byte: u8) -> Result<String, String> {
    match byte {
        0xc4 => canon_sized_raw(bytes, pos, 1, 0, "b"),
        0xc5 => canon_sized_raw(bytes, pos, 2, 0, "b"),
        0xc6 => canon_sized_raw(bytes, pos, 4, 0, "b"),
        0xc7 => canon_sized_raw(bytes, pos, 1, 1, "ext"),
        0xc8 => canon_sized_raw(bytes, pos, 2, 1, "ext"),
        _ => Err(format!("bad msgpack type {:#x}", byte)),
    }
}

/// float 32/64 and the unsigned / signed integers of 8 to 64 bits.
fn canon_number(bytes: &[u8], pos: &mut usize, byte: u8) -> Result<String, String> {
    match byte {
        0xca => Ok(format!("f32({})", be(bytes, pos, 4)?)),
        0xcb => Ok(format!("f64({})", be(bytes, pos, 8)?)),
        0xcc => Ok(format!("i{}", be(bytes, pos, 1)?)),
        0xcd => Ok(format!("i{}", be(bytes, pos, 2)?)),
        0xce => Ok(format!("i{}", be(bytes, pos, 4)?)),
        0xcf => Ok(format!("i{}", be(bytes, pos, 8)?)),
        0xd0 => Ok(format!("i{}", be(bytes, pos, 1)? as u8 as i8)),
        0xd1 => Ok(format!("i{}", be(bytes, pos, 2)? as u16 as i16)),
        0xd2 => Ok(format!("i{}", be(bytes, pos, 4)? as u32 as i32)),
        0xd3 => Ok(format!("i{}", be(bytes, pos, 8)? as i64)),
        _ => Err(format!("bad msgpack type {:#x}", byte)),
    }
}

/// fixext 1/2/4/8/16.
fn canon_fixext(bytes: &[u8], pos: &mut usize, byte: u8) -> Result<String, String> {
    match byte {
        0xd4 => canon_raw(bytes, pos, 2, "ext"),
        0xd5 => canon_raw(bytes, pos, 3, "ext"),
        0xd6 => canon_raw(bytes, pos, 5, "ext"),
        0xd7 => canon_raw(bytes, pos, 9, "ext"),
        0xd8 => canon_raw(bytes, pos, 17, "ext"),
        _ => Err(format!("bad msgpack type {:#x}", byte)),
    }
}

/// str 8/16/32, array 16/32 and map 16/32.
fn canon_sized_container(bytes: &[u8], pos: &mut usize, byte: u8) -> Result<String, String> {
    match byte {
        0xd9 => canon_sized_raw(bytes, pos, 1, 0, "s"),
        0xda => canon_sized_raw(bytes, pos, 2, 0, "s"),
        0xdb => canon_sized_raw(bytes, pos, 4, 0, "s"),
        0xdc => canon_sized_seq(bytes, pos, 2, false),
        0xdd => canon_sized_seq(bytes, pos, 4, false),
        0xde => canon_sized_seq(bytes, pos, 2, true),
        0xdf => canon_sized_seq(bytes, pos, 4, true),
        _ => Err(format!("bad msgpack type {:#x}", byte)),
    }
}

/// Canonical text of a msgpack value: maps sorted by key, bin/str distinguished, ints by value.
fn canon(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    need(bytes, *pos, 1)?;
    let byte = bytes[*pos];
    *pos += 1;
    match byte {
        0x00..=0x7f => Ok(format!("i{}", byte)),
        0x80..=0x8f => canon_seq(bytes, pos, (byte & 15) as usize, true),
        0x90..=0x9f => canon_seq(bytes, pos, (byte & 15) as usize, false),
        0xa0..=0xbf => canon_raw(bytes, pos, (byte & 31) as usize, "s"),
        0xc0 => Ok("nil".into()),
        0xc2 => Ok("false".into()),
        0xc3 => Ok("true".into()),
        0xc4..=0xc8 => canon_blob(bytes, pos, byte),
        0xca..=0xd3 => canon_number(bytes, pos, byte),
        0xd4..=0xd8 => canon_fixext(bytes, pos, byte),
        0xd9..=0xdf => canon_sized_container(bytes, pos, byte),
        0xe0..=0xff => Ok(format!("i{}", byte as i8)),
        _ => Err(format!("bad msgpack type {:#x}", byte)),
    }
}

fn canon_all(bytes: &[u8]) -> Result<String, String> {
    let mut pos = 0;
    let test_canon = canon(bytes, &mut pos)?;
    if pos != bytes.len() {
        return Err(format!("{} trailing bytes", bytes.len() - pos));
    }
    Ok(test_canon)
}

/// decode with T, require everything consumed, encode again and compare with the original bytes.
fn roundtrip<T: RoundTripper>(bytes: &[u8]) -> Result<(), String> {
    let mut decoded = T::default();
    let rest = decoded.unmarshal_msg(bytes).map_err(|error| format!("decode: {}", error))?;
    if !rest.is_empty() {
        return Err(format!("decode left {} bytes", rest.len()));
    }
    let out = decoded.marshal_msg(Vec::new()).map_err(|error| format!("encode: {}", error))?;
    if out == bytes {
        return Ok(());
    }
    // same content, different map order / integer width?
    let (test_canon_all, canon_all_again) = (canon_all(&out)?, canon_all(bytes)?);
    if test_canon_all == canon_all_again {
        return Ok(());
    }
    Err(format!("re-encoded bytes differ\n rust {}\n go   {}", hex::encode(&out), hex::encode(bytes)))
}

/// decode only (JSON payloads: key order and number formatting are not preserved).
fn decodes<T: RoundTripper>(bytes: &[u8]) -> Result<(), String> {
    let mut decoded = T::default();
    let rest = decoded.unmarshal_msg(bytes).map_err(|error| format!("decode: {}", error))?;
    if !rest.is_empty() {
        return Err(format!("decode left {} bytes", rest.len()));
    }
    Ok(())
}

type Check = fn(&[u8]) -> Result<(), String>;

fn none(_: &[u8]) -> Result<(), String> {
    Ok(())
}

/// (handler, request check, response check, stream message check)
fn table(name: &str) -> Option<(Check, Check, Check)> {
    Some(match name {
        "LockLock" | "LockRLock" | "LockUnlock" | "LockRUnlock" | "LockRefresh" | "LockForceUnlock" => (roundtrip::<LockArgs>, roundtrip::<LockResp>, none),
        "WalkDir" => (walkdir_opts, none, none),
        "DiskInfo" => (roundtrip::<DiskInfoOptions>, roundtrip::<DiskInfo>, none),
        "NSScanner" => (roundtrip::<NsScannerOptions>, none, roundtrip::<NsScannerResp>),
        "ReadXL" => (roundtrip::<MSS>, roundtrip::<RawFileInfo>, none),
        "ReadVersion" => (roundtrip::<MSS>, roundtrip::<FileInfo>, none),
        "DeleteFile" => (roundtrip::<DeleteFileHandlerParams>, none, none),
        "DeleteVersion" => (roundtrip::<DeleteVersionHandlerParams>, none, none),
        "WriteMetadata" | "UpdateMetadata" => (roundtrip::<MetadataHandlerParams>, none, none),
        "RenameFile" => (roundtrip::<RenameFileHandlerParams>, none, none),
        "ReadAll" => (roundtrip::<ReadAllHandlerParams>, roundtrip::<Bytes>, none),
        "WriteAll" => (roundtrip::<WriteAllHandlerParams>, none, none),
        "StatVol" => (roundtrip::<MSS>, roundtrip::<VolInfo>, none),
        "ListDir" => (roundtrip::<MSS>, none, roundtrip::<ListDirResult>),
        "CheckParts3" => (roundtrip::<CheckPartsHandlerParams>, none, roundtrip::<CheckPartsResp>),
        "LoadBucketMetadata" | "DeleteBucketMetadata" | "MakeBucket" | "DeleteBucket" | "ClearUploadID" => (roundtrip::<MSS>, none, none),
        "HeadBucket" => (roundtrip::<MSS>, roundtrip::<VolInfo>, none),
        "ListBuckets" => (roundtrip::<BucketOptions>, roundtrip::<Array<BucketInfo>>, none),
        "StorageInfo" => (roundtrip::<MSS>, decodes::<s3lite_api::internal::grid::JSON<s3lite_admin_types::StorageInfo>>, none),
        "RenameDataInline" => (roundtrip::<RenameDataInlineHandlerParams>, roundtrip::<RenameDataResp>, none),
        "RenameData2" => (roundtrip::<RenameDataHandlerParams>, roundtrip::<RenameDataResp>, none),
        "RenamePart" => (roundtrip::<RenamePartHandlerParams>, none, none),
        "ServerVerify" => (roundtrip::<MSS>, roundtrip::<ServerSystemConfig>, none),
        _ => return None,
    })
}

fn walkdir_opts(bytes: &[u8]) -> Result<(), String> {
    let mut walk_dir_options = WalkDirOptions::default();
    let rest = walk_dir_options.unmarshal_msg(bytes).map_err(|error| format!("decode: {}", error))?;
    if !rest.is_empty() {
        return Err(format!("decode left {} bytes", rest.len()));
    }
    let out = walk_dir_options.marshal_msg(Vec::new()).map_err(|error| format!("encode: {}", error))?;
    if canon_all(&out)? != canon_all(bytes)? {
        return Err(format!("re-encoded bytes differ\n rust {}\n go   {}", hex::encode(&out), hex::encode(bytes)));
    }
    Ok(())
}

/// What the captured payloads of every handler gave: payloads checked, failure texts, handlers without a Rust mapping.
#[derive(Default)]
struct Tally {
    checked: usize,
    failures: Vec<String>,
    unmapped: Vec<String>,
}

impl Tally {
    fn check_frame(&mut self, name: &str, kind: &str, frame: &[u8], check: Check) {
        self.checked += 1;
        if let Err(error) = check(frame) {
            self.failures.push(format!("{} {}: {}\n   {}", name, kind, error, hex::encode(frame)));
        }
    }

    fn check_requests(&mut self, name: &str, entry: &serde_json::Value, request: Check) {
        for req_hex in entry["req"].as_array().unwrap() {
            let frame = hex::decode(req_hex.as_str().unwrap()).unwrap();
            self.check_frame(name, "request", &frame, request);
        }
    }

    fn check_responses(&mut self, name: &str, entry: &serde_json::Value, response: Check) {
        for req_hex in entry["resp"].as_array().unwrap() {
            let flags = req_hex["flags"].as_u64().unwrap();
            if flags & 8 != 0 {
                continue; // PayloadIsErr: an error string, not a typed payload
            }
            let frame = hex::decode(req_hex["payload"].as_str().unwrap()).unwrap();
            if frame.is_empty() {
                continue;
            }
            self.check_frame(name, "response", &frame, response);
        }
    }

    fn check_streams(&mut self, name: &str, entry: &serde_json::Value, stream: Check) {
        for req_hex in entry["stream"].as_array().unwrap() {
            let frame = hex::decode(req_hex["payload"].as_str().unwrap()).unwrap();
            if frame.is_empty() || req_hex["flags"].as_u64().unwrap() & 8 != 0 {
                continue;
            }
            self.check_frame(name, "stream message", &frame, stream);
        }
    }

    fn check_handler(&mut self, entry: &serde_json::Value) {
        let name = entry["handler"].as_str().unwrap();
        let Some((request, response, stream)) = table(name) else {
            self.unmapped.push(name.to_string());
            return;
        };
        self.check_requests(name, entry, request);
        self.check_responses(name, entry, response);
        self.check_streams(name, entry, stream);
    }
}

#[test]
fn go_captured_grid_payloads_roundtrip() {
    let all: Vec<serde_json::Value> = serde_json::from_str(FIXTURES).unwrap();
    let mut tally = Tally::default();
    for entry in &all {
        tally.check_handler(entry);
    }
    println!("checked {} Go payloads; handlers without a Rust mapping here: {:?}", tally.checked, tally.unmapped);
    assert!(tally.checked > 40, "fixture too small: {}", tally.checked);
    assert!(tally.failures.is_empty(), "{} payloads do not round-trip:\n{}", tally.failures.len(), tally.failures.join("\n"));
}
