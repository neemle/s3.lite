//! Single records of the system bucket, put together from the inline data of the `xl.meta` files of the drives.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value as Json, json};

use crate::msgpack::Value;
use crate::structure::HASH_BYTES;
use crate::{SYSTEM_BUCKET, dare, xlmeta};

#[derive(Debug)]
pub struct Record {
    /// the stored bytes
    pub data: Vec<u8>,
    /// the names of the system entries, then of the user entries, each sorted
    pub keys: Vec<String>,
    pub meta: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug)]
pub enum Found {
    Absent,
    NotInline,
    Record(Record),
}

/// the newest version of an xl.meta: its object fields and its inline shard
fn newest(data: &[u8]) -> Result<(Value, Option<Vec<u8>>), String> {
    let meta = xlmeta::parse(data)?;
    let body = &meta.versions.first().ok_or("no version")?.1;
    let object = body.get("V2Obj").ok_or("the newest version is not an object")?.clone();
    let inline = meta.inline.first().and_then(|(_, shard)| shard.bytes());
    Ok((object, inline.map(|shard| shard.get(HASH_BYTES..).unwrap_or_default().to_vec())))
}

fn number(fields: &Value, name: &str) -> Result<usize, String> {
    let value = fields.get(name).and_then(Value::int);
    value.and_then(|v| usize::try_from(v).ok()).ok_or_else(|| format!("no {name}"))
}

fn entries(fields: &Value, map: &str, keys: &mut Vec<String>, meta: &mut BTreeMap<String, Vec<u8>>) {
    let mut found: Vec<(String, Vec<u8>)> = fields.get(map).map_or(&[][..], Value::entries).iter()
        .map(|(key, value)| (key.name(), value.bytes().unwrap_or_default().to_vec()))
        .collect();
    found.sort();
    keys.extend(found.iter().map(|(key, _)| key.clone()));
    meta.extend(found);
}

/// the record at `relative` below the system bucket
pub fn read(drives: &[PathBuf], relative: &str) -> Result<Found, String> {
    let mut shards = BTreeMap::new();
    let mut fields = None;
    for drive in drives {
        let path = drive.join(SYSTEM_BUCKET).join(relative).join("xl.meta");
        if !path.exists() {
            continue;
        }
        let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (object, inline) = newest(&data).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some(shard) = inline else { return Ok(Found::NotInline) };
        shards.insert(number(&object, "EcIndex")?, shard);
        fields = Some(object);
    }
    let Some(fields) = fields else { return Ok(Found::Absent) };
    let mut data = Vec::new();
    for index in 1..=number(&fields, "EcM")? {
        data.extend_from_slice(shards.get(&index).ok_or_else(|| format!("{relative}: no data shard {index}"))?);
    }
    data.truncate(number(&fields, "Size")?);
    let (mut keys, mut meta) = (Vec::new(), BTreeMap::new());
    entries(&fields, "MetaSys", &mut keys, &mut meta);
    entries(&fields, "MetaUsr", &mut keys, &mut meta);
    Ok(Found::Record(Record { data, keys, meta }))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// the record as JSON: `text` is what is stored, `hex` and `plain` its plaintext (absent for a sealed record without key)
fn describe(record: &Record, relative: &str, kms_key: Option<&str>) -> Json {
    let sealed = record.keys.iter().any(|key| key.to_lowercase().contains("server-side-encryption"));
    let mut out = json!({
        "size": record.data.len(),
        "meta keys": record.keys,
        "sealed": sealed,
        "head": hex(&record.data[..record.data.len().min(16)]),
        "text": String::from_utf8_lossy(&record.data),
    });
    let plain = match (sealed, kms_key) {
        (false, _) => Some(Ok(record.data.clone())),
        (true, Some(key)) => Some(dare::unseal(record, relative, key)),
        (true, None) => None,
    };
    match plain {
        Some(Ok(plain)) => {
            out["hex"] = hex(&plain).into();
            out["plain"] = String::from_utf8_lossy(&plain).into_owned().into();
        }
        Some(Err(error)) => return json!({"error": format!("{relative} does not decrypt: {error}")}),
        None => {}
    }
    out
}

pub fn report(drives: &[PathBuf], relative: &str, kms_key: Option<&str>) -> Result<Json, String> {
    Ok(match read(drives, relative)? {
        Found::Absent => Json::Null,
        Found::NotInline => json!({"error": "the record is not inline"}),
        Found::Record(record) => describe(&record, relative, kms_key),
    })
}
