//! The form of what a server put on a drive: names and kinds, not values, under paths without random ids.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::{Map, Value as Json, json};

use crate::SYSTEM_BUCKET;
use crate::msgpack::{Value, unpack};
use crate::record::hex;
use crate::xlmeta::{self, XlMeta};

/// bookkeeping that changes by itself
const VOLATILE: &str = concat!(
    r"/(tmp|\.trash)/|\.usage|\.tracker|\.bloomcycle|background-ops|\.heal|data-usage|scanner|\.metacache|ilm-stats|",
    r"replication/|\.minio\.sys/buckets/\."
);
/// the bitrot hash in front of an inline shard
pub const HASH_BYTES: usize = 32;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern")
}


fn is_hex_digest(part: &str) -> bool {
    part.len() == 64 && part.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_long_id(part: &str) -> bool {
    part.len() >= 40 && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// a path without the random ids in it
pub fn generic(path: &str) -> String {
    let uuid = pattern(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(x\d+)?");
    let replaced = uuid.replace_all(path, "<uuid>");
    let parts = replaced.split('/').enumerate().map(|(index, part)| match part {
        _ if index == 0 => part,
        _ if is_hex_digest(part) => "<hex>",
        _ if is_long_id(part) => "<id>",
        _ => part,
    });
    parts.collect::<Vec<_>>().join("/")
}

/// the generic path of a file for its structure: the directory of a pending upload is a digest of bucket and object, the
/// same for both writers, so it stays; the access key of a temporary credential is random
pub fn key_of(relative: &str) -> String {
    let digest = pattern(r"^\.minio\.sys/multipart/([0-9a-f]{64})/(.*)$");
    if let Some(found) = digest.captures(relative) {
        return format!("{SYSTEM_BUCKET}/multipart/{}/{}", &found[1], generic(&found[2]));
    }
    let temporary = pattern(r"^(\.minio\.sys/config/iam/sts/)[^/]+/");
    generic(&temporary.replace(relative, "${1}<key>/"))
}

/// names and kinds of a stored JSON document
fn json_shape(value: &Json) -> Json {
    match value {
        Json::Object(entries) => entries.iter().map(|(k, v)| (k.clone(), json_shape(v))).collect::<Map<_, _>>().into(),
        Json::Array(items) => items.first().map(json_shape).into_iter().collect::<Vec<_>>().into(),
        Json::String(_) => "str".into(),
        Json::Bool(_) => "bool".into(),
        Json::Number(_) => "number".into(),
        Json::Null => "null".into(),
    }
}

/// names and kinds of a stored MessagePack value
fn shape(value: &Value) -> Json {
    match value {
        Value::Map(entries) => entries.iter().map(|(k, v)| (k.name(), shape(v))).collect::<Map<_, _>>().into(),
        Value::List(items) => items.first().map(shape).into_iter().collect::<Vec<_>>().into(),
        Value::Str(_) => "str".into(),
        Value::Bin(_) => "bytes".into(),
        Value::Bool(_) => "bool".into(),
        Value::Int(_) | Value::Float(_) => "number".into(),
        Value::Ext => "ext".into(),
        Value::Nil => "null".into(),
    }
}

/// the names of a document in the order written; for a list, its items
fn key_order(document: &Json) -> Json {
    match document {
        Json::Object(entries) => entries.keys().cloned().collect::<Vec<_>>().into(),
        other => other.clone(),
    }
}

fn headed_msgpack(data: &[u8]) -> Option<Json> {
    let headers: [&[u8]; 3] = [b"\x01\x00\x01\x00", b"\x01\x00\x02\x00", b"\x01\x00\x03\x00"];
    if data.len() <= 5 || !headers.contains(&&data[..4]) {
        return None;
    }
    let mut reader = crate::msgpack::Reader::new(data, 4);
    let value = reader.value().ok()?;
    let order: Vec<String> = value.entries().iter().map(|(key, _)| key.name()).collect();
    let trailing = data.len() - reader.position();
    Some(json!({"header": hex(&data[..4]), "msgpack": shape(&value), "key order": order, "trailing bytes": trailing}))
}

fn content_shape(data: &[u8]) -> Json {
    if matches!(data.first(), Some(b'{' | b'[')) {
        if let Ok(document) = serde_json::from_slice::<Json>(data) {
            return json!({"json": json_shape(&document), "key order": key_order(&document)});
        }
    }
    if let Some(found) = headed_msgpack(data) {
        return found;
    }
    let kind = if data.is_empty() { "empty" } else { "len>0" };
    let first = if data.len() < 8 { hex(&data[..data.len().min(1)]) } else { "-".to_string() };
    json!({"opaque": kind, "first byte": first})
}

fn plain(value: &Value) -> Json {
    match value {
        Value::Int(number) => i64::try_from(*number).map_or(Json::Null, Json::from),
        Value::Bool(value) => Json::from(*value),
        Value::Nil => Json::Null,
        other => shape(other),
    }
}

fn names(record: &Value, map: &str) -> Vec<String> {
    let mut names: Vec<String> = record.get(map).map_or(&[][..], Value::entries).iter().map(|(k, _)| k.name()).collect();
    names.sort();
    names
}

fn version_shape(header: &Value, body: &Value) -> Result<Json, String> {
    let fields = header.items();
    let field = |at: usize| fields.get(at).map(plain).ok_or("a version header is too short");
    let keys: Vec<String> = body.entries().iter().map(|(key, _)| key.name()).collect();
    let mut out = Map::new();
    out.insert("header fields".into(), fields.len().into());
    for (name, at) in [("type", 3), ("flags", 4), ("parity", 5), ("data", 6)] {
        out.insert(name.into(), field(at)?);
    }
    out.insert("body keys".into(), keys.into());
    out.insert("writer version set".into(), body.get("v").is_some_and(Value::is_set).into());
    for name in ["V2Obj", "DelObj"] {
        let Some(record) = body.get(name) else { continue };
        let order: Vec<String> = record.entries().iter().map(|(key, _)| key.name()).collect();
        out.insert(format!("{name} keys"), order.into());
        out.insert("MetaSys".into(), names(record, "MetaSys").into());
        out.insert("MetaUsr".into(), names(record, "MetaUsr").into());
        let null: Vec<&str> = ["MetaSys", "MetaUsr", "PartETags", "PartASizes"]
            .into_iter()
            .filter(|key| record.get(key) == Some(&Value::Nil))
            .collect();
        out.insert("null maps".into(), null.into());
    }
    Ok(out.into())
}

fn meta_shape(meta: &XlMeta, relative: &str) -> Result<Json, String> {
    let versions = meta.versions.iter().map(|(header, body)| version_shape(header, body));
    let versions = versions.collect::<Result<Vec<_>, _>>()?;
    let mut out = json!({
        "format": meta.format,
        "checksum marker": hex(&[meta.checksum_marker]),
        "block marker": hex(&[meta.block_marker]),
        "header version": plain(&meta.header_version),
        "meta version": plain(&meta.meta_version),
        "versions": versions,
        "inline": !meta.inline.is_empty(),
    });
    let system = relative.starts_with(".minio.sys/") && !relative.starts_with(".minio.sys/multipart");
    if let Some((_, shard)) = meta.inline.first().filter(|_| system) {
        // a system record on one drive: the bitrot hash, then the record itself
        let shard = shard.bytes().ok_or("inline data is not binary")?;
        out["record"] = content_shape(shard.get(HASH_BYTES..).unwrap_or_default());
    }
    Ok(out)
}

fn xl_shape(data: &[u8], relative: &str) -> Json {
    if !data.starts_with(xlmeta::MAGIC) {
        return json!({"magic": hex(&data[..data.len().min(4)])});
    }
    let found = xlmeta::parse(data).and_then(|meta| meta_shape(&meta, relative));
    found.unwrap_or_else(|error| json!({"unreadable": error}))
}

fn file_shape(name: &str, relative: &str, data: &[u8]) -> Result<Json, String> {
    if name == "xl.meta" {
        return Ok(xl_shape(data, relative));
    }
    if name == "format.json" {
        let document: Json = serde_json::from_slice(data).map_err(|e| format!("{relative}: {e}"))?;
        let newline = data.ends_with(b"\n");
        return Ok(json!({"json": json_shape(&document), "key order": key_order(&document), "newline": newline}));
    }
    if name.ends_with(".meta") {
        return Ok(content_shape(data));
    }
    Ok(json!({"file": "data"}))
}

/// the same text for equal values, whatever the order of their names
fn canonical(value: &Json) -> String {
    match value {
        Json::Object(entries) => {
            let sorted: BTreeMap<&String, String> = entries.iter().map(|(k, v)| (k, canonical(v))).collect();
            let parts: Vec<String> = sorted.iter().map(|(k, v)| format!("{}: {v}", Json::from(k.as_str()))).collect();
            format!("{{{}}}", parts.join(", "))
        }
        Json::Array(items) => format!("[{}]", items.iter().map(canonical).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

/// one entry for each shape of a generic path, in an order that does not depend on the names the shapes came from
pub fn collapse(found: BTreeMap<String, Vec<Json>>) -> Map<String, Json> {
    let mut out = Map::new();
    for (mut key, shapes) in found {
        let distinct: BTreeMap<String, Json> = shapes.into_iter().map(|shape| (canonical(&shape), shape)).collect();
        for shape in distinct.into_values() {
            out.insert(key.clone(), shape);
            key.push('+');
        }
    }
    out
}

fn walk(directory: &Path, prefix: &str, files: &mut Vec<String>) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", directory.display());
    for entry in fs::read_dir(directory).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let relative = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().map_err(failed)?.is_dir() {
            walk(&entry.path(), &format!("{relative}/"), files)?;
        } else {
            files.push(relative);
        }
    }
    Ok(())
}

/// {generic path: structure} of one drive
pub fn of_drive(drive: &Path) -> Result<Json, String> {
    let volatile = pattern(VOLATILE);
    let mut files = Vec::new();
    walk(drive, "", &mut files)?;
    let mut found: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    for relative in files {
        if volatile.is_match(&format!("/{relative}")) || relative.contains("bed-feature") {
            continue;
        }
        let data = fs::read(drive.join(&relative)).map_err(|e| format!("{relative}: {e}"))?;
        let name = relative.rsplit('/').next().unwrap_or_default();
        let shape = file_shape(name, &relative, &data)?;
        found.entry(key_of(&relative)).or_default().push(shape);
    }
    if found.is_empty() {
        return Err(format!("{}: nothing stored", drive.display()));
    }
    Ok(collapse(found).into())
}
