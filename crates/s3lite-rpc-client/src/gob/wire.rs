//! Go `encoding/gob` wire format (DOS-83) for the few message types that peer REST exchanges with Go nodes:
//! the object / drive / net / site speedtest results, the replication MRF stream and the profiling data map.
//!
//! A gob stream is a sequence of messages `uint length | int type id | body`. A negative id announces a type
//! (a `wireType` struct), a positive one is a value of that type. Types are described by `Schema`, values are
//! `Val` trees; `vendor::gob` uses this module (`gob::wire`) for the Rust types `schema_for` knows by name (the JSON form of the
//! Rust value is converted to and from the gob value, so this module does not depend on the peer REST types).
#![warn(unused_must_use)]
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;

/// Type description of a gob value (the Go type, by structure).
#[derive(Clone, Debug)]
pub(crate) enum Schema {
    Int,
    Uint,
    Bytes,
    Str,
    Slice(Box<Schema>),
    Map(Box<Schema>, Box<Schema>),
    Struct(&'static str, Vec<(&'static str, &'static str, Schema)>),
}

/// A decoded / to be encoded gob value. A struct holds its non zero fields by Go field name.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    Bytes(Vec<u8>),
    Str(String),
    List(Vec<Val>),
    Map(Vec<(Val, Val)>),
    Struct(Vec<(String, Val)>),
}

const FIRST_USER_ID: i64 = 65;
const MAX_MESSAGE: u64 = 1 << 30;

// ---- primitives ----

fn put_uint(out: &mut Vec<u8>, u: u64) {
    if u < 128 {
        out.push(u as u8);
        return;
    }
    let b = u.to_be_bytes();
    let skip = b.iter().take_while(|x| **x == 0).count();
    out.push((256 - (8 - skip)) as u8);
    out.extend_from_slice(&b[skip..]);
}

fn put_int(out: &mut Vec<u8>, i: i64) {
    let u = if i < 0 { (!(i as u64) << 1) | 1 } else { (i as u64) << 1 };
    put_uint(out, u);
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_uint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn take<'a>(c: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if c.len() < n {
        return Err(anyhow!("unexpected EOF"));
    }
    let (a, b) = c.split_at(n);
    *c = b;
    Ok(a)
}

fn get_uint(c: &mut &[u8]) -> Result<u64> {
    let b = take(c, 1)?[0];
    if b < 128 {
        return Ok(b as u64);
    }
    let n = 256 - b as usize;
    if n == 0 || n > 8 {
        return Err(anyhow!("gob: encoded unsigned integer out of range"));
    }
    Ok(take(c, n)?.iter().fold(0u64, |a, x| (a << 8) | *x as u64))
}

fn get_int(c: &mut &[u8]) -> Result<i64> {
    let u = get_uint(c)?;
    Ok(if u & 1 != 0 { !(u >> 1) as i64 } else { (u >> 1) as i64 })
}

fn get_bytes(c: &mut &[u8]) -> Result<Vec<u8>> {
    let n = get_uint(c)? as usize;
    Ok(take(c, n)?.to_vec())
}

fn get_string(c: &mut &[u8]) -> Result<String> {
    Ok(String::from_utf8_lossy(&get_bytes(c)?).to_string())
}

// ---- encoder ----

/// Encoder keeps the types it has sent, like a `gob.Encoder`: the first value of a type is preceded by its definition.
#[derive(Default)]
pub struct Encoder {
    ids: Vec<(String, i64)>,
}

fn type_name(s: &Schema) -> String {
    match s {
        Schema::Int => "int".into(),
        Schema::Uint => "uint".into(),
        Schema::Bytes => "[]uint8".into(),
        Schema::Str => "string".into(),
        Schema::Slice(e) => format!("[]{}", type_name(e)),
        Schema::Map(k, v) => format!("map[{}]{}", type_name(k), type_name(v)),
        Schema::Struct(n, _) => n.to_string(),
    }
}

fn basic_id(s: &Schema) -> Option<i64> {
    Some(match s {
        Schema::Int => 2,
        Schema::Uint => 3,
        Schema::Bytes => 5,
        Schema::Str => 6,
        _ => return None,
    })
}

fn children(s: &Schema) -> Vec<&Schema> {
    match s {
        Schema::Slice(e) => vec![&**e],
        Schema::Map(k, v) => vec![&**k, &**v],
        Schema::Struct(_, f) => f.iter().map(|(_, _, t)| t).collect(),
        _ => vec![],
    }
}

fn message(out: &mut Vec<u8>, body: &[u8]) {
    put_uint(out, body.len() as u64);
    out.extend_from_slice(body);
}

fn put_common(bytes: &mut Vec<u8>, name: &str, id: i64) {
    put_uint(bytes, 1);
    put_uint(bytes, 1);
    put_bytes(bytes, name.as_bytes());
    put_uint(bytes, 1);
    put_int(bytes, id);
    put_uint(bytes, 0);
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder::default()
    }

    fn id_of(&self, s: &Schema) -> i64 {
        let n = type_name(s);
        basic_id(s).or_else(|| self.ids.iter().find(|(k, _)| *k == n).map(|(_, i)| *i)).unwrap_or(0)
    }

    // assign gives every new composite type of `s` an id (parent before children, as Go does) and queues it.
    fn assign<'a>(&mut self, s: &'a Schema, queue: &mut Vec<&'a Schema>) {
        if basic_id(s).is_some() || self.ids.iter().any(|(k, _)| *k == type_name(s)) {
            return;
        }
        self.ids.push((type_name(s), FIRST_USER_ID + self.ids.len() as i64));
        queue.push(s);
        for c in children(s) {
            self.assign(c, queue);
        }
    }

    fn def_message(&self, s: &Schema) -> Vec<u8> {
        let (name, id) = (type_name(s), self.id_of(s));
        let mut b = Vec::new();
        put_int(&mut b, -id);
        match s {
            Schema::Struct(_, f) => self.put_struct_def(&mut b, &name, id, f),
            _ => {
                put_uint(&mut b, if matches!(s, Schema::Slice(_)) { 2 } else { 4 });
                put_common(&mut b, &name, id);
                for c in children(s) {
                    put_uint(&mut b, 1);
                    put_int(&mut b, self.id_of(c));
                }
            }
        }
        put_uint(&mut b, 0);
        put_uint(&mut b, 0);
        let mut out = Vec::new();
        message(&mut out, &b);
        out
    }

    fn put_struct_def(&self, bytes: &mut Vec<u8>, name: &str, id: i64, f: &[(&'static str, &'static str, Schema)]) {
        put_uint(bytes, 3);
        put_common(bytes, name, id);
        put_uint(bytes, 1);
        put_uint(bytes, f.len() as u64);
        for (fname, _, ft) in f {
            put_uint(bytes, 1);
            put_bytes(bytes, fname.as_bytes());
            put_uint(bytes, 1);
            put_int(bytes, self.id_of(ft));
            put_uint(bytes, 0);
        }
    }

    /// Encode returns the bytes to send for one value: the definitions of the types not sent yet, then the value.
    pub fn encode(&mut self, schema: &Schema, v: &Val) -> Result<Vec<u8>> {
        let mut queue = Vec::new();
        self.assign(schema, &mut queue);
        let mut out = Vec::new();
        for s in queue {
            out.extend(self.def_message(s));
        }
        let mut body = Vec::new();
        put_int(&mut body, self.id_of(schema));
        if !matches!(schema, Schema::Struct(..)) {
            put_uint(&mut body, 0); // a value that is not a struct is sent as a "singleton": field delta 0 first
        }
        put_val(&mut body, schema, v)?;
        message(&mut out, &body);
        Ok(out)
    }
}

fn is_zero(v: &Val) -> bool {
    match v {
        Val::Bool(b) => !*b,
        Val::Int(i) => *i == 0,
        Val::Uint(u) => *u == 0,
        Val::Float(f) => *f == 0.0,
        Val::Bytes(b) => b.is_empty(),
        Val::Str(s) => s.is_empty(),
        Val::List(l) => l.is_empty(),
        Val::Map(m) => m.is_empty(),
        Val::Struct(_) => false,
    }
}

fn put_val(bytes: &mut Vec<u8>, s: &Schema, v: &Val) -> Result<()> {
    match (s, v) {
        (Schema::Slice(e), Val::List(l)) => {
            put_uint(bytes, l.len() as u64);
            l.iter().try_for_each(|x| put_val(bytes, e, x))
        }
        (Schema::Map(k, e), Val::Map(m)) => {
            put_uint(bytes, m.len() as u64);
            m.iter().try_for_each(|(x, y)| put_val(bytes, k, x).and_then(|_| put_val(bytes, e, y)))
        }
        (Schema::Struct(_, f), Val::Struct(values)) => put_struct(bytes, f, values),
        _ => put_scalar(bytes, s, v),
    }
}

fn put_scalar(b: &mut Vec<u8>, s: &Schema, v: &Val) -> Result<()> {
    match (s, v) {
        (Schema::Int, Val::Int(x)) => put_int(b, *x),
        (Schema::Uint, Val::Uint(x)) => put_uint(b, *x),
        (Schema::Bytes, Val::Bytes(x)) => put_bytes(b, x),
        (Schema::Str, Val::Str(x)) => put_bytes(b, x.as_bytes()),
        _ => return Err(anyhow!("gob: value does not match type {}", type_name(s))),
    }
    Ok(())
}

fn put_struct(bytes: &mut Vec<u8>, fields: &[(&'static str, &'static str, Schema)], values: &[(String, Val)]) -> Result<()> {
    let mut previous: i64 = -1;
    for (i, (name, _, ft)) in fields.iter().enumerate() {
        let Some((_, v)) = values.iter().find(|(n, _)| n == name) else { continue };
        if is_zero(v) {
            continue;
        }
        put_uint(bytes, (i as i64 - previous) as u64);
        previous = i as i64;
        put_val(bytes, ft, v)?;
    }
    put_uint(bytes, 0);
    Ok(())
}

// ---- decoder ----

#[derive(Clone, Debug)]
enum Def {
    Struct(Vec<(String, i64)>),
    Slice(i64),
    Map(i64, i64),
}

/// Decoder state of a gob stream: the type definitions received so far.
#[derive(Default)]
pub struct Decoder {
    defs: HashMap<i64, Def>,
}

// walk reads a struct body: for every field present it calls `f(field index, body)`.
fn walk(c: &mut &[u8], mut f: impl FnMut(i64, &mut &[u8]) -> Result<()>) -> Result<()> {
    let mut index: i64 = -1;
    loop {
        let delta = get_uint(c)?;
        if delta == 0 {
            return Ok(());
        }
        index += delta as i64;
        f(index, c)?;
    }
}

fn read_common(c: &mut &[u8]) -> Result<(String, i64)> {
    let (mut name, mut id) = (String::new(), 0);
    walk(c, |i, c| {
        match i {
            0 => name = get_string(c)?,
            1 => id = get_int(c)?,
            _ => return Err(anyhow!("gob: bad CommonType")),
        }
        Ok(())
    })?;
    Ok((name, id))
}

fn read_fields(c: &mut &[u8]) -> Result<Vec<(String, i64)>> {
    let n = get_uint(c)? as usize;
    let mut out = Vec::new();
    for _ in 0..n.min(c.len()) {
        let (mut name, mut id) = (String::new(), 0);
        walk(c, |i, c| {
            match i {
                0 => name = get_string(c)?,
                _ => id = get_int(c)?,
            }
            Ok(())
        })?;
        out.push((name, id));
    }
    Ok(out)
}

fn read_slice_def(c: &mut &[u8]) -> Result<Def> {
    let mut element = 0;
    walk(c, |i, c| {
        match i {
            0 => drop(read_common(c)?),
            1 => element = get_int(c)?,
            _ => return Err(anyhow!("gob: bad sliceType")),
        }
        Ok(())
    })?;
    Ok(Def::Slice(element))
}

fn read_map_def(c: &mut &[u8]) -> Result<Def> {
    let (mut key, mut element) = (0, 0);
    walk(c, |i, c| {
        match i {
            0 => drop(read_common(c)?),
            1 => key = get_int(c)?,
            2 => element = get_int(c)?,
            _ => return Err(anyhow!("gob: bad mapType")),
        }
        Ok(())
    })?;
    Ok(Def::Map(key, element))
}

fn read_struct_def(c: &mut &[u8]) -> Result<Def> {
    let mut fields = Vec::new();
    walk(c, |i, c| {
        match i {
            0 => drop(read_common(c)?),
            1 => fields = read_fields(c)?,
            _ => return Err(anyhow!("gob: bad structType")),
        }
        Ok(())
    })?;
    Ok(Def::Struct(fields))
}

// read_def parses the wireType struct that follows a negative type id.
fn read_def(c: &mut &[u8]) -> Result<Def> {
    let mut found = None;
    walk(c, |kind, c| {
        found = Some(match kind {
            1 => read_slice_def(c)?,
            2 => read_struct_def(c)?,
            3 => read_map_def(c)?,
            _ => return Err(anyhow!("gob: unsupported type definition")),
        });
        Ok(())
    })?;
    found.ok_or_else(|| anyhow!("gob: empty type definition"))
}

fn read_message<R: Read>(reader: &mut R) -> Result<Vec<u8>> {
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

impl Decoder {
    pub fn new() -> Decoder {
        Decoder::default()
    }

    /// decode reads messages until one carries a value (type definitions are remembered) and returns it.
    pub fn decode<R: Read>(&mut self, reader: &mut R) -> Result<Val> {
        loop {
            let body = read_message(reader)?;
            let mut c = &body[..];
            let id = get_int(&mut c)?;
            if id < 0 {
                let def = read_def(&mut c)?;
                self.defs.insert(-id, def);
                continue;
            }
            if !matches!(self.defs.get(&id), Some(Def::Struct(_))) {
                get_uint(&mut c)?;
            }
            return self.read_val(id, &mut c, 0);
        }
    }

    fn read_val(&self, id: i64, c: &mut &[u8], depth: u32) -> Result<Val> {
        if depth > 32 {
            return Err(anyhow!("gob: type too deep"));
        }
        Ok(match id {
            1 => Val::Bool(get_uint(c)? != 0),
            2 => Val::Int(get_int(c)?),
            3 => Val::Uint(get_uint(c)?),
            4 => Val::Float(f64::from_bits(get_uint(c)?.swap_bytes())),
            5 => Val::Bytes(get_bytes(c)?),
            6 => Val::Str(get_string(c)?),
            _ => self.read_composite(id, c, depth)?,
        })
    }

    fn read_composite(&self, id: i64, c: &mut &[u8], depth: u32) -> Result<Val> {
        match self.defs.get(&id) {
            Some(Def::Slice(e)) => {
                let n = get_uint(c)? as usize;
                let mut l = Vec::new();
                for _ in 0..n.min(c.len()) {
                    l.push(self.read_val(*e, c, depth + 1)?);
                }
                Ok(Val::List(l))
            }
            Some(Def::Map(k, e)) => {
                let n = get_uint(c)? as usize;
                let mut m = Vec::new();
                for _ in 0..n.min(c.len()) {
                    m.push((self.read_val(*k, c, depth + 1)?, self.read_val(*e, c, depth + 1)?));
                }
                Ok(Val::Map(m))
            }
            Some(Def::Struct(f)) => {
                let mut out = Vec::new();
                walk(c, |i, c| {
                    let (name, fid) = f.get(i as usize).ok_or_else(|| anyhow!("gob: bad field number {i}"))?;
                    out.push((name.clone(), self.read_val(*fid, c, depth + 1)?));
                    Ok(())
                })?;
                Ok(Val::Struct(out))
            }
            None => Err(anyhow!("gob: unknown type id {id}")),
        }
    }
}

// ---- serde_json <-> gob values, for the types known by name ----

use Schema as S;

fn st(name: &'static str, f: Vec<(&'static str, &'static str, Schema)>) -> Schema {
    S::Struct(name, f)
}

fn list(e: Schema) -> Schema {
    S::Slice(Box::new(e))
}

fn drive_perf() -> Schema {
    st("DrivePerf", vec![
        ("Path", "path", S::Str),
        ("ReadThroughput", "readThroughput", S::Uint),
        ("WriteThroughput", "writeThroughput", S::Uint),
        ("Error", "error", S::Str),
    ])
}

fn drive_speed_test_result() -> Schema {
    st("DriveSpeedTestResult", vec![
        ("Version", "version", S::Str),
        ("Endpoint", "endpoint", S::Str),
        ("DrivePerf", "drivePerf", list(drive_perf())),
        ("Error", "string", S::Str),
    ])
}

fn speed_test_result() -> Schema {
    st("SpeedTestResult", vec![
        ("Endpoint", "Endpoint", S::Str),
        ("Uploads", "Uploads", S::Uint),
        ("Downloads", "Downloads", S::Uint),
        ("UploadTimes", "UploadTimes", list(S::Int)),
        ("DownloadTimes", "DownloadTimes", list(S::Int)),
        ("DownloadTTFB", "DownloadTTFB", list(S::Int)),
        ("Error", "Error", S::Str),
    ])
}

fn netperf_node_result() -> Schema {
    st("NetperfNodeResult", vec![
        ("Endpoint", "endpoint", S::Str),
        ("TX", "tx", S::Uint),
        ("RX", "rx", S::Uint),
        ("Error", "error", S::Str),
    ])
}

fn site_net_perf_node_result() -> Schema {
    st("SiteNetPerfNodeResult", vec![
        ("Endpoint", "endpoint", S::Str),
        ("TX", "tx", S::Uint),
        ("TXTotalDuration", "txTotalDuration", S::Int),
        ("RX", "rx", S::Uint),
        ("RXTotalDuration", "rxTotalDuration", S::Int),
        ("TotalConn", "totalConn", S::Uint),
        ("Error", "error", S::Str),
    ])
}

fn replication_mrf() -> Schema {
    st("ReplicationMRF", vec![
        ("NodeName", "nodeName", S::Str),
        ("Bucket", "bucket", S::Str),
        ("Object", "object", S::Str),
        ("VersionID", "versionId", S::Str),
        ("RetryCount", "retryCount", S::Int),
        ("Err", "error", S::Str),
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
            Some(S::Map(Box::new(S::Str), Box::new(S::Bytes)))
        }
        _ => None,
    }
}

fn json_bytes(v: &Value) -> Vec<u8> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect()).unwrap_or_default()
}

fn json_list(e: &Schema, v: &Value) -> Result<Vec<Val>> {
    v.as_array().map(std::vec::Vec::as_slice).unwrap_or(&[]).iter().map(|x| to_val(e, x)).collect()
}

fn json_fields(f: &[(&'static str, &'static str, Schema)], v: &Value) -> Result<Vec<(String, Val)>> {
    f.iter().map(|(go, js, t)| to_val(t, &v[*js]).map(|x| (go.to_string(), x))).collect()
}

/// to_val converts the JSON form of a Rust value into a gob value of type `s` (null and missing members are zero).
pub(crate) fn to_val(s: &Schema, v: &Value) -> Result<Val> {
    Ok(match s {
        S::Int => Val::Int(v.as_i64().unwrap_or(0)),
        S::Uint => Val::Uint(v.as_u64().unwrap_or(0)),
        S::Str => Val::Str(v.as_str().unwrap_or("").to_string()),
        S::Bytes => Val::Bytes(json_bytes(v)),
        S::Slice(e) => Val::List(json_list(e, v)?),
        S::Map(k, e) => Val::Map(map_pairs(k, e, v)?),
        S::Struct(_, f) => Val::Struct(json_fields(f, v)?),
    })
}

fn map_pairs(k: &Schema, e: &Schema, v: &Value) -> Result<Vec<(Val, Val)>> {
    let Some(o) = v.as_object() else { return Ok(Vec::new()) };
    o.iter().map(|(key, x)| Ok((to_val(k, &Value::String(key.clone()))?, to_val(e, x)?))).collect()
}

fn zero_json(s: &Schema) -> Value {
    match s {
        S::Int | S::Uint => Value::from(0),
        S::Str => Value::String(String::new()),
        S::Bytes | S::Slice(_) => Value::Array(Vec::new()),
        S::Map(..) => Value::Object(Default::default()),
        S::Struct(_, f) => Value::Object(f.iter().map(|(_, js, t)| (js.to_string(), zero_json(t))).collect()),
    }
}

fn struct_json(f: &[(&'static str, &'static str, Schema)], values: &[(String, Val)]) -> Value {
    Value::Object(f.iter().map(|(go, js, t)| {
        let x = values.iter().find(|(n, _)| n == go).map(|(_, x)| from_val(t, x));
        (js.to_string(), x.unwrap_or_else(|| zero_json(t)))
    }).collect())
}

/// from_val converts a decoded gob value into the JSON form of the Rust type `s` describes (absent members are zero).
pub(crate) fn from_val(s: &Schema, v: &Val) -> Value {
    match (s, v) {
        (S::Int, Val::Int(i)) => Value::from(*i),
        (S::Int, Val::Uint(u)) => Value::from(*u as i64),
        (S::Uint, Val::Uint(u)) => Value::from(*u),
        (S::Uint, Val::Int(i)) => Value::from((*i).max(0) as u64),
        (S::Str, Val::Str(x)) => Value::String(x.clone()),
        (S::Bytes, Val::Bytes(x)) => Value::Array(x.iter().map(|b| Value::from(*b)).collect()),
        (S::Slice(e), Val::List(l)) => Value::Array(l.iter().map(|x| from_val(e, x)).collect()),
        (S::Map(k, e), Val::Map(m)) => map_json(k, e, m),
        (S::Struct(_, f), Val::Struct(values)) => struct_json(f, values),
        _ => zero_json(s),
    }
}

fn map_json(k: &Schema, e: &Schema, m: &[(Val, Val)]) -> Value {
    Value::Object(m.iter().filter_map(|(key, x)| match from_val(k, key) {
        Value::String(name) => Some((name, from_val(e, x))),
        _ => None,
    }).collect())
}

/// encode_value is the gob bytes of `v` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn encode_value<T: serde::Serialize + ?Sized>(enc: &mut Encoder, v: &T) -> Option<Result<Vec<u8>>> {
    let schema = schema_for(std::any::type_name::<T>())?;
    let json = match serde_json::to_value(v) {
        Ok(j) => j,
        Err(e) => return Some(Err(anyhow!("gob: encode: {e}"))),
    };
    Some(to_val(&schema, &json).and_then(|value| enc.encode(&schema, &value)))
}

/// decode_value reads the next gob value as `T` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn decode_value<T: serde::de::DeserializeOwned, R: Read>(dec: &mut Decoder, reader: &mut R) -> Option<Result<T>> {
    let schema = schema_for(std::any::type_name::<T>())?;
    let json = match dec.decode(reader) {
        Ok(value) => from_val(&schema, &value),
        Err(e) => return Some(Err(e)),
    };
    Some(serde_json::from_value(json).map_err(|e| anyhow!("gob: decode: {e}")))
}
