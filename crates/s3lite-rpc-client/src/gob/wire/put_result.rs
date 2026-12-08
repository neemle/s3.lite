use anyhow::{Result, anyhow};
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::Schema;
use crate::gob::wire::constants::MAX_MESSAGE;

// ---- primitives ----

pub(super) fn put_uint(out: &mut Vec<u8>, value: u64) {
    if value < 128 {
        out.push(value as u8);
        return;
    }
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|x| **x == 0).count();
    out.push((256 - (8 - skip)) as u8);
    out.extend_from_slice(&bytes[skip..]);
}

pub(super) fn put_int(out: &mut Vec<u8>, i: i64) {
    let unsigned = if i < 0 { (!(i as u64) << 1) | 1 } else { (i as u64) << 1 };
    put_uint(out, unsigned);
}

pub(super) fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_uint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub(super) fn type_name(schema: &Schema) -> String {
    match schema {
        Schema::Int => "int".into(),
        Schema::Uint => "uint".into(),
        Schema::Bytes => "[]uint8".into(),
        Schema::Str => "string".into(),
        Schema::Slice(element) => format!("[]{}", type_name(element)),
        Schema::Map(k, value) => format!("map[{}]{}", type_name(k), type_name(value)),
        Schema::Struct(n, _) => n.to_string(),
    }
}

pub(super) fn basic_id(schema: &Schema) -> Option<i64> {
    Some(match schema {
        Schema::Int => 2,
        Schema::Uint => 3,
        Schema::Bytes => 5,
        Schema::Str => 6,
        _ => return None,
    })
}

pub(super) fn children(schema: &Schema) -> Vec<&Schema> {
    match schema {
        Schema::Slice(element) => vec![&**element],
        Schema::Map(k, value) => vec![&**k, &**value],
        Schema::Struct(_, f) => f.iter().map(|(_, _, field_schema)| field_schema).collect(),
        _ => vec![],
    }
}

pub(super) fn message(out: &mut Vec<u8>, body: &[u8]) {
    put_uint(out, body.len() as u64);
    out.extend_from_slice(body);
}

pub(super) fn put_common(bytes: &mut Vec<u8>, name: &str, id: i64) {
    put_uint(bytes, 1);
    put_uint(bytes, 1);
    put_bytes(bytes, name.as_bytes());
    put_uint(bytes, 1);
    put_int(bytes, id);
    put_uint(bytes, 0);
}

/// The gob bytes of the JSON form of a value of the type `schema` (null and missing members are zero).
pub(super) fn put_json(out: &mut Vec<u8>, schema: &Schema, value: &Value) {
    match schema {
        Schema::Int => put_int(out, value.as_i64().unwrap_or(0)),
        Schema::Uint => put_uint(out, value.as_u64().unwrap_or(0)),
        Schema::Str => put_bytes(out, value.as_str().unwrap_or("").as_bytes()),
        Schema::Bytes => put_bytes(out, &json_bytes(value)),
        Schema::Slice(element) => {
            let items = value.as_array().map(std::vec::Vec::as_slice).unwrap_or(&[]);
            put_uint(out, items.len() as u64);
            items.iter().for_each(|item| put_json(out, element, item));
        }
        Schema::Map(k, element) => {
            let pairs: Vec<_> = value.as_object().into_iter().flatten().collect();
            put_uint(out, pairs.len() as u64);
            pairs.into_iter().for_each(|(key, item)| {
                put_json(out, k, &Value::String(key.clone()));
                put_json(out, element, item);
            });
        }
        Schema::Struct(_, f) => put_struct(out, f, value),
    }
}

// A struct: the fields that are not zero, each behind its field number delta, then 0. A field is zero when its
// encoding is the single byte 0 (0, "", an empty list, an empty map).
fn put_struct(bytes: &mut Vec<u8>, fields: &[(&'static str, &'static str, Schema)], value: &Value) {
    let mut previous: i64 = -1;
    for (i, (_, json_name, field_schema)) in fields.iter().enumerate() {
        let mut field = Vec::new();
        put_json(&mut field, field_schema, &value[*json_name]);
        if field == [0] {
            continue;
        }
        put_uint(bytes, (i as i64 - previous) as u64);
        previous = i as i64;
        bytes.extend_from_slice(&field);
    }
    put_uint(bytes, 0);
}

pub(super) fn read_message<R: Read + ?Sized>(reader: &mut R) -> Result<Vec<u8>> {
    let mut first = [0u8; 1];
    if reader.read(&mut first)? == 0 {
        return Err(anyhow!("EOF"));
    }
    let n = if first[0] < 128 {
        first[0] as u64
    } else {
        let k = 256 - first[0] as usize;
        let mut buffer = [0u8; 8];
        if k > 8 {
            return Err(anyhow!("gob: bad message length"));
        }
        reader.read_exact(&mut buffer[8 - k..]).map_err(|_| anyhow!("unexpected EOF"))?;
        u64::from_be_bytes(buffer)
    };
    if n > MAX_MESSAGE {
        return Err(anyhow!("gob: message too large"));
    }
    // `n` is the sender's claim (up to maxMessage): the buffer grows only as bytes arrive
    s3lite_rt::bounded::read_exact_vec(reader, n as usize).map_err(|_| anyhow!("unexpected EOF"))
}

// ---- serde_json <-> gob values, for the types known by name ----


fn st(name: &'static str, f: Vec<(&'static str, &'static str, Schema)>) -> Schema {
    Schema::Struct(name, f)
}

pub(super) fn list(element: Schema) -> Schema {
    Schema::Slice(Box::new(element))
}

fn drive_perf() -> Schema {
    st("DrivePerf", vec![
        ("Path", "path", Schema::Str),
        ("ReadThroughput", "readThroughput", Schema::Uint),
        ("WriteThroughput", "writeThroughput", Schema::Uint),
        ("Error", "error", Schema::Str),
    ])
}

fn drive_speed_test_result() -> Schema {
    st("DriveSpeedTestResult", vec![
        ("Version", "version", Schema::Str),
        ("Endpoint", "endpoint", Schema::Str),
        ("DrivePerf", "drivePerf", list(drive_perf())),
        ("Error", "string", Schema::Str),
    ])
}

fn speed_test_result() -> Schema {
    st("SpeedTestResult", vec![
        ("Endpoint", "Endpoint", Schema::Str),
        ("Uploads", "Uploads", Schema::Uint),
        ("Downloads", "Downloads", Schema::Uint),
        ("UploadTimes", "UploadTimes", list(Schema::Int)),
        ("DownloadTimes", "DownloadTimes", list(Schema::Int)),
        ("DownloadTTFB", "DownloadTTFB", list(Schema::Int)),
        ("Error", "Error", Schema::Str),
    ])
}

fn netperf_node_result() -> Schema {
    st("NetperfNodeResult", vec![
        ("Endpoint", "endpoint", Schema::Str),
        ("TX", "tx", Schema::Uint),
        ("RX", "rx", Schema::Uint),
        ("Error", "error", Schema::Str),
    ])
}

fn site_net_perf_node_result() -> Schema {
    st("SiteNetPerfNodeResult", vec![
        ("Endpoint", "endpoint", Schema::Str),
        ("TX", "tx", Schema::Uint),
        ("TXTotalDuration", "txTotalDuration", Schema::Int),
        ("RX", "rx", Schema::Uint),
        ("RXTotalDuration", "rxTotalDuration", Schema::Int),
        ("TotalConn", "totalConn", Schema::Uint),
        ("Error", "error", Schema::Str),
    ])
}

fn replication_mrf() -> Schema {
    st("ReplicationMRF", vec![
        ("NodeName", "nodeName", Schema::Str),
        ("Bucket", "bucket", Schema::Str),
        ("Object", "object", Schema::Str),
        ("VersionID", "versionId", Schema::Str),
        ("RetryCount", "retryCount", Schema::Int),
        ("Err", "error", Schema::Str),
    ])
}

/// schema_for returns the type of a Rust type (`std::any::type_name`) that crosses to the reference nodes in gob
/// format.
pub(crate) fn schema_for(rust_type: &str) -> Option<Schema> {
    let short = rust_type.rsplit("::").next().unwrap_or(rust_type);
    match short {
        "DriveSpeedTestResult" => Some(drive_speed_test_result()),
        "SpeedTestResult" => Some(speed_test_result()),
        "NetperfNodeResult" => Some(netperf_node_result()),
        "SiteNetPerfNodeResult" => Some(site_net_perf_node_result()),
        "ReplicationMRF" => Some(replication_mrf()),
        _ if rust_type.ends_with("HashMap<alloc::string::String, alloc::vec::Vec<u8>>") => {
            Some(Schema::Map(Box::new(Schema::Str), Box::new(Schema::Bytes)))
        }
        _ => None,
    }
}

fn json_bytes(value: &Value) -> Vec<u8> {
    value.as_array().map(|array| array.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests;
