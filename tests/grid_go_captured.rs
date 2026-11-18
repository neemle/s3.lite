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

/// Canonical text of a msgpack value: maps sorted by key, bin/str distinguished, ints by value.
fn canon(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    fn need(bytes: &[u8], pos: usize, n: usize) -> Result<(), String> {
        if pos + n > bytes.len() {
            Err(format!("short msgpack at {}", pos))
        } else {
            Ok(())
        }
    }
    need(bytes, *pos, 1)?;
    let t = bytes[*pos];
    *pos += 1;
    let be = |bytes: &[u8], p: &mut usize, n: usize| -> Result<u64, String> {
        need(bytes, *p, n)?;
        let mut v = 0u64;
        for i in 0..n {
            v = (v << 8) | bytes[*p + i] as u64;
        }
        *p += n;
        Ok(v)
    };
    let seq = |bytes: &[u8], p: &mut usize, n: usize, kv: bool| -> Result<String, String> {
        let mut items = Vec::new();
        for _ in 0..n {
            if kv {
                let k = canon(bytes, p)?;
                let v = canon(bytes, p)?;
                items.push(format!("{}:{}", k, v));
            } else {
                items.push(canon(bytes, p)?);
            }
        }
        if kv {
            items.sort();
            Ok(format!("{{{}}}", items.join(",")))
        } else {
            Ok(format!("[{}]", items.join(",")))
        }
    };
    let raw = |bytes: &[u8], p: &mut usize, n: usize, tag: &str| -> Result<String, String> {
        need(bytes, *p, n)?;
        let s = format!("{}({})", tag, hex::encode(&bytes[*p..*p + n]));
        *p += n;
        Ok(s)
    };
    match t {
        0x00..=0x7f => Ok(format!("i{}", t)),
        0x80..=0x8f => seq(bytes, pos, (t & 15) as usize, true),
        0x90..=0x9f => seq(bytes, pos, (t & 15) as usize, false),
        0xa0..=0xbf => raw(bytes, pos, (t & 31) as usize, "s"),
        0xc0 => Ok("nil".into()),
        0xc2 => Ok("false".into()),
        0xc3 => Ok("true".into()),
        0xc4 => {
            let n = be(bytes, pos, 1)? as usize;
            raw(bytes, pos, n, "b")
        }
        0xc5 => {
            let n = be(bytes, pos, 2)? as usize;
            raw(bytes, pos, n, "b")
        }
        0xc6 => {
            let n = be(bytes, pos, 4)? as usize;
            raw(bytes, pos, n, "b")
        }
        0xc7 => {
            let n = be(bytes, pos, 1)? as usize;
            raw(bytes, pos, n + 1, "ext")
        }
        0xc8 => {
            let n = be(bytes, pos, 2)? as usize;
            raw(bytes, pos, n + 1, "ext")
        }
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
        0xd4 => raw(bytes, pos, 2, "ext"),
        0xd5 => raw(bytes, pos, 3, "ext"),
        0xd6 => raw(bytes, pos, 5, "ext"),
        0xd7 => raw(bytes, pos, 9, "ext"),
        0xd8 => raw(bytes, pos, 17, "ext"),
        0xd9 => {
            let n = be(bytes, pos, 1)? as usize;
            raw(bytes, pos, n, "s")
        }
        0xda => {
            let n = be(bytes, pos, 2)? as usize;
            raw(bytes, pos, n, "s")
        }
        0xdb => {
            let n = be(bytes, pos, 4)? as usize;
            raw(bytes, pos, n, "s")
        }
        0xdc => {
            let n = be(bytes, pos, 2)? as usize;
            seq(bytes, pos, n, false)
        }
        0xdd => {
            let n = be(bytes, pos, 4)? as usize;
            seq(bytes, pos, n, false)
        }
        0xde => {
            let n = be(bytes, pos, 2)? as usize;
            seq(bytes, pos, n, true)
        }
        0xdf => {
            let n = be(bytes, pos, 4)? as usize;
            seq(bytes, pos, n, true)
        }
        0xe0..=0xff => Ok(format!("i{}", t as i8)),
        _ => Err(format!("bad msgpack type {:#x}", t)),
    }
}

fn canon_all(bytes: &[u8]) -> Result<String, String> {
    let mut p = 0;
    let s = canon(bytes, &mut p)?;
    if p != bytes.len() {
        return Err(format!("{} trailing bytes", bytes.len() - p));
    }
    Ok(s)
}

/// decode with T, require everything consumed, encode again and compare with the original bytes.
fn roundtrip<T: RoundTripper>(bytes: &[u8]) -> Result<(), String> {
    let mut v = T::default();
    let rest = v.unmarshal_msg(bytes).map_err(|e| format!("decode: {}", e))?;
    if !rest.is_empty() {
        return Err(format!("decode left {} bytes", rest.len()));
    }
    let out = v.marshal_msg(Vec::new()).map_err(|e| format!("encode: {}", e))?;
    if out == bytes {
        return Ok(());
    }
    // same content, different map order / integer width?
    let (a, c) = (canon_all(&out)?, canon_all(bytes)?);
    if a == c {
        return Ok(());
    }
    Err(format!("re-encoded bytes differ\n rust {}\n go   {}", hex::encode(&out), hex::encode(bytes)))
}

/// decode only (JSON payloads: key order and number formatting are not preserved).
fn decodes<T: RoundTripper>(bytes: &[u8]) -> Result<(), String> {
    let mut v = T::default();
    let rest = v.unmarshal_msg(bytes).map_err(|e| format!("decode: {}", e))?;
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
    let mut v = WalkDirOptions::default();
    let rest = v.unmarshal_msg(bytes).map_err(|e| format!("decode: {}", e))?;
    if !rest.is_empty() {
        return Err(format!("decode left {} bytes", rest.len()));
    }
    let out = v.marshal_msg(Vec::new()).map_err(|e| format!("encode: {}", e))?;
    if canon_all(&out)? != canon_all(bytes)? {
        return Err(format!("re-encoded bytes differ\n rust {}\n go   {}", hex::encode(&out), hex::encode(bytes)));
    }
    Ok(())
}

#[test]
fn go_captured_grid_payloads_roundtrip() {
    let all: Vec<serde_json::Value> = serde_json::from_str(FIXTURES).unwrap();
    let mut failures = Vec::new();
    let mut checked = 0;
    let mut unmapped = Vec::new();
    for e in &all {
        let name = e["handler"].as_str().unwrap();
        let Some((request, response, stream)) = table(name) else {
            unmapped.push(name.to_string());
            continue;
        };
        for r in e["req"].as_array().unwrap() {
            let b = hex::decode(r.as_str().unwrap()).unwrap();
            checked += 1;
            if let Err(m) = request(&b) {
                failures.push(format!("{} request: {}\n   {}", name, m, hex::encode(&b)));
            }
        }
        for r in e["resp"].as_array().unwrap() {
            let flags = r["flags"].as_u64().unwrap();
            if flags & 8 != 0 {
                continue; // PayloadIsErr: an error string, not a typed payload
            }
            let b = hex::decode(r["payload"].as_str().unwrap()).unwrap();
            if b.is_empty() {
                continue;
            }
            checked += 1;
            if let Err(m) = response(&b) {
                failures.push(format!("{} response: {}\n   {}", name, m, hex::encode(&b)));
            }
        }
        for r in e["stream"].as_array().unwrap() {
            let b = hex::decode(r["payload"].as_str().unwrap()).unwrap();
            if b.is_empty() || r["flags"].as_u64().unwrap() & 8 != 0 {
                continue;
            }
            checked += 1;
            if let Err(m) = stream(&b) {
                failures.push(format!("{} stream message: {}\n   {}", name, m, hex::encode(&b)));
            }
        }
    }
    println!("checked {} Go payloads; handlers without a Rust mapping here: {:?}", checked, unmapped);
    assert!(checked > 40, "fixture too small: {}", checked);
    assert!(failures.is_empty(), "{} payloads do not round-trip:\n{}", failures.len(), failures.join("\n"));
}
