use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::schema::Schema;
use crate::gob::wire::val::Val;
use crate::gob::wire::constants::MAX_MESSAGE;
use crate::gob::wire::val_json::to_val;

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

fn is_zero(value: &Val) -> bool {
    match value {
        Val::Bool(flag) => !*flag,
        Val::Int(i) => *i == 0,
        Val::Uint(number) => *number == 0,
        Val::Float(f) => *f == 0.0,
        Val::Bytes(bytes) => bytes.is_empty(),
        Val::Str(text) => text.is_empty(),
        Val::List(list) => list.is_empty(),
        Val::Map(map) => map.is_empty(),
        Val::Struct(_) => false,
    }
}

pub(super) fn put_val(bytes: &mut Vec<u8>, schema: &Schema, value: &Val) -> Result<()> {
    match (schema, value) {
        (Schema::Slice(element), Val::List(list)) => {
            put_uint(bytes, list.len() as u64);
            list.iter().try_for_each(|x| put_val(bytes, element, x))
        }
        (Schema::Map(k, element), Val::Map(map)) => {
            put_uint(bytes, map.len() as u64);
            map.iter().try_for_each(|(x, y)| put_val(bytes, k, x).and_then(|_| put_val(bytes, element, y)))
        }
        (Schema::Struct(_, f), Val::Struct(values)) => put_struct(bytes, f, values),
        _ => put_scalar(bytes, schema, value),
    }
}

fn put_scalar(buffer: &mut Vec<u8>, schema: &Schema, value: &Val) -> Result<()> {
    match (schema, value) {
        (Schema::Int, Val::Int(x)) => put_int(buffer, *x),
        (Schema::Uint, Val::Uint(x)) => put_uint(buffer, *x),
        (Schema::Bytes, Val::Bytes(x)) => put_bytes(buffer, x),
        (Schema::Str, Val::Str(x)) => put_bytes(buffer, x.as_bytes()),
        _ => return Err(anyhow!("gob: value does not match type {}", type_name(schema))),
    }
    Ok(())
}

fn put_struct(bytes: &mut Vec<u8>, fields: &[(&'static str, &'static str, Schema)], values: &[(String, Val)]) -> Result<()> {
    let mut previous: i64 = -1;
    for (i, (name, _, ft)) in fields.iter().enumerate() {
        let Some((_, value)) = values.iter().find(|(n, _)| n == name) else { continue };
        if is_zero(value) {
            continue;
        }
        put_uint(bytes, (i as i64 - previous) as u64);
        previous = i as i64;
        put_val(bytes, ft, value)?;
    }
    put_uint(bytes, 0);
    Ok(())
}

pub(super) fn read_message<R: Read>(reader: &mut R) -> Result<Vec<u8>> {
    let mut first = [0u8; 1];
    if reader.read(&mut first)? == 0 {
        return Err(anyhow!("EOF"));
    }
    let n = if first[0] < 128 {
        first[0] as u64
    } else {
        let k = 256 - first[0] as usize;
        let mut buffer = [0u8; 8];
        if k == 0 || k > 8 {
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

/// schema_for returns the Go type of a Rust type (`std::any::type_name`) that crosses to Go nodes in gob format.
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

pub(super) fn json_bytes(value: &Value) -> Vec<u8> {
    value.as_array().map(|array| array.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect()).unwrap_or_default()
}

pub(super) fn json_list(element: &Schema, value: &Value) -> Result<Vec<Val>> {
    value.as_array().map(std::vec::Vec::as_slice).unwrap_or(&[]).iter().map(|x| to_val(element, x)).collect()
}

pub(super) fn json_fields(f: &[(&'static str, &'static str, Schema)], value: &Value) -> Result<Vec<(String, Val)>> {
    f.iter().map(|(go, js, field_schema)| to_val(field_schema, &value[*js]).map(|x| (go.to_string(), x))).collect()
}
