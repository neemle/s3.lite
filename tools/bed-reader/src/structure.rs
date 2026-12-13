//! The form of what a server put on a drive: names and kinds, not values, under paths without random ids.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::{Map, Value as Json, json};

use crate::SYSTEM_BUCKET;
use crate::msgpack::Value;
use crate::record::{after_hash, hex, metadata};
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
fn shape(value: &Value) -> Result<Json, String> {
    Ok(match value {
        Value::Map(entries) => {
            let named = entries.iter().map(|(k, v)| Ok::<_, String>((k.name()?, shape(v)?)));
            let named = named.collect::<Result<Map<_, _>, String>>()?;
            if named.len() != entries.len() {
                return Err("two names read the same".to_string());
            }
            named.into()
        }
        Value::List(items) => items.first().map(shape).transpose()?.into_iter().collect::<Vec<_>>().into(),
        Value::Str(_) => "str".into(),
        Value::Bin(_) => "bytes".into(),
        Value::Bool(_) => "bool".into(),
        Value::Int(_) | Value::Float(_) => "number".into(),
        Value::Ext => "ext".into(),
        Value::Nil => "null".into(),
    })
}

/// the names of a document in the order written; for a list, its items
fn key_order(document: &Json) -> Json {
    match document {
        Json::Object(entries) => entries.keys().cloned().collect::<Vec<_>>().into(),
        other => other.clone(),
    }
}

/// nothing when the data has no such header; an error when it has one and what follows cannot be read
fn headed_msgpack(data: &[u8]) -> Result<Option<Json>, String> {
    let headers: [&[u8]; 3] = [b"\x01\x00\x01\x00", b"\x01\x00\x02\x00", b"\x01\x00\x03\x00"];
    if data.len() <= 5 || !headers.contains(&&data[..4]) {
        return Ok(None);
    }
    let mut reader = crate::msgpack::Reader::new(data, 4);
    let value = reader.value()?;
    let order = match &value {
        Value::Map(entries) => entries.iter().map(|(key, _)| key.name()).collect::<Result<Vec<_>, _>>()?,
        _ => Vec::new(),
    };
    let trailing = data.len() - reader.position();
    let shape = shape(&value)?;
    Ok(Some(json!({"header": hex(&data[..4]), "msgpack": shape, "key order": order, "trailing bytes": trailing})))
}

fn content_shape(data: &[u8]) -> Result<Json, String> {
    if matches!(data.first(), Some(b'{' | b'['))
        && let Ok(document) = serde_json::from_slice::<Json>(data)
    {
        return Ok(json!({"json": json_shape(&document), "key order": key_order(&document)}));
    }
    if let Some(found) = headed_msgpack(data)? {
        return Ok(found);
    }
    Ok(opaque(data))
}

/// what is known of bytes that are no document
fn opaque(data: &[u8]) -> Json {
    let kind = if data.is_empty() { "empty" } else { "len>0" };
    let first = if data.len() < 8 { hex(&data[..data.len().min(1)]) } else { "-".to_string() };
    json!({"opaque": kind, "first byte": first})
}

fn number(value: &Value) -> Result<Json, String> {
    let number = value.int().ok_or("a version field is not a number")?;
    let signed = i64::try_from(number).map(Json::from);
    signed.or_else(|_| u64::try_from(number).map(Json::from)).map_err(|e| e.to_string())
}

fn names(record: &Value, map: &str) -> Result<Vec<String>, String> {
    Ok(metadata(record, map)?.into_iter().map(|(name, _)| name).collect())
}

fn version_shape(header: &Value, body: &Value) -> Result<Json, String> {
    let Value::List(fields) = header else { return Err("a version header is not a list".to_string()) };
    let field = |at: usize| -> Result<Json, String> { number(fields.get(at).ok_or("a version header is too short")?) };
    let keys = body.map_of("a version")?.iter().map(|(key, _)| key.name()).collect::<Result<Vec<_>, _>>()?;
    let mut out = Map::new();
    out.insert("header fields".into(), fields.len().into());
    for (name, at) in [("type", 3), ("flags", 4), ("parity", 5), ("data", 6)] {
        out.insert(name.into(), field(at)?);
    }
    out.insert("body keys".into(), keys.into());
    out.insert("writer version set".into(), body.get("v").is_some_and(Value::is_set).into());
    for name in ["V2Obj", "DelObj"] {
        let Some(record) = body.get(name) else { continue };
        let order = record.map_of(name)?.iter().map(|(key, _)| key.name()).collect::<Result<Vec<_>, _>>()?;
        out.insert(format!("{name} keys"), order.into());
        out.insert("MetaSys".into(), names(record, "MetaSys")?.into());
        out.insert("MetaUsr".into(), names(record, "MetaUsr")?.into());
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
        "header version": number(&meta.header_version)?,
        "meta version": number(&meta.meta_version)?,
        "versions": versions,
        "inline": !meta.inline.is_empty(),
    });
    let system = relative.starts_with(".minio.sys/") && !relative.starts_with(".minio.sys/multipart");
    if let Some((_, shard)) = meta.inline.first().filter(|_| system) {
        // a system record on one drive: the bitrot hash, then the record itself, or one shard of it
        let shard = after_hash(shard.binary("inline data")?)?;
        let newest = meta.versions.first().and_then(|(_, body)| body.get("V2Obj")?.get("EcM")?.int());
        out["record"] = match content_shape(shard) {
            Ok(shape) => shape,
            // one data shard of several is a part of the record and need not read as a whole one
            Err(_) if newest != Some(1) => opaque(shard),
            Err(error) => return Err(error),
        };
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
        return content_shape(data);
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
        let name = entry.file_name().into_string();
        let name = name.map_err(|name| format!("{}: a name that is not UTF-8: {name:?}", directory.display()))?;
        let relative = format!("{prefix}{name}");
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
