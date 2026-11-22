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
pub(crate) enum Val {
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

fn put_uint(out: &mut Vec<u8>, value: u64) {
    if value < 128 {
        out.push(value as u8);
        return;
    }
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|x| **x == 0).count();
    out.push((256 - (8 - skip)) as u8);
    out.extend_from_slice(&bytes[skip..]);
}

fn put_int(out: &mut Vec<u8>, i: i64) {
    let unsigned = if i < 0 { (!(i as u64) << 1) | 1 } else { (i as u64) << 1 };
    put_uint(out, unsigned);
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_uint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

// ---- encoder ----

/// Encoder keeps the types it has sent, like a `gob.Encoder`: the first value of a type is preceded by its definition.
#[derive(Default)]
pub(crate) struct Encoder {
    ids: Vec<(String, i64)>,
}

fn type_name(schema: &Schema) -> String {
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

fn basic_id(schema: &Schema) -> Option<i64> {
    Some(match schema {
        Schema::Int => 2,
        Schema::Uint => 3,
        Schema::Bytes => 5,
        Schema::Str => 6,
        _ => return None,
    })
}

fn children(schema: &Schema) -> Vec<&Schema> {
    match schema {
        Schema::Slice(element) => vec![&**element],
        Schema::Map(k, value) => vec![&**k, &**value],
        Schema::Struct(_, f) => f.iter().map(|(_, _, field_schema)| field_schema).collect(),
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

    fn id_of(&self, schema: &Schema) -> i64 {
        let n = type_name(schema);
        basic_id(schema).or_else(|| self.ids.iter().find(|(k, _)| *k == n).map(|(_, i)| *i)).unwrap_or(0)
    }

    // assign gives every new composite type of `s` an id (parent before children, as Go does) and queues it.
    fn assign<'a>(&mut self, schema: &'a Schema, queue: &mut Vec<&'a Schema>) {
        if basic_id(schema).is_some() || self.ids.iter().any(|(k, _)| *k == type_name(schema)) {
            return;
        }
        self.ids.push((type_name(schema), FIRST_USER_ID + self.ids.len() as i64));
        queue.push(schema);
        for child in children(schema) {
            self.assign(child, queue);
        }
    }

    fn def_message(&self, schema: &Schema) -> Vec<u8> {
        let (name, id) = (type_name(schema), self.id_of(schema));
        let mut buffer = Vec::new();
        put_int(&mut buffer, -id);
        match schema {
            Schema::Struct(_, f) => self.put_struct_def(&mut buffer, &name, id, f),
            _ => {
                put_uint(&mut buffer, if matches!(schema, Schema::Slice(_)) { 2 } else { 4 });
                put_common(&mut buffer, &name, id);
                for child in children(schema) {
                    put_uint(&mut buffer, 1);
                    put_int(&mut buffer, self.id_of(child));
                }
            }
        }
        put_uint(&mut buffer, 0);
        put_uint(&mut buffer, 0);
        let mut out = Vec::new();
        message(&mut out, &buffer);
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
    pub fn encode(&mut self, schema: &Schema, value: &Val) -> Result<Vec<u8>> {
        let mut queue = Vec::new();
        self.assign(schema, &mut queue);
        let mut out = Vec::new();
        for queued in queue {
            out.extend(self.def_message(queued));
        }
        let mut body = Vec::new();
        put_int(&mut body, self.id_of(schema));
        if !matches!(schema, Schema::Struct(..)) {
            put_uint(&mut body, 0); // a value that is not a struct is sent as a "singleton": field delta 0 first
        }
        put_val(&mut body, schema, value)?;
        message(&mut out, &body);
        Ok(out)
    }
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

fn put_val(bytes: &mut Vec<u8>, schema: &Schema, value: &Val) -> Result<()> {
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

/// A read position in one gob message body: the primitives consume from the front and advance it.
struct Cursor<'a> {
    remaining: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(body: &'a [u8]) -> Self {
        Self { remaining: body }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining.len() < n {
            return Err(anyhow!("unexpected EOF"));
        }
        let (head, tail) = self.remaining.split_at(n);
        self.remaining = tail;
        Ok(head)
    }

    fn uint(&mut self) -> Result<u64> {
        let byte = self.take(1)?[0];
        if byte < 128 {
            return Ok(byte as u64);
        }
        let n = 256 - byte as usize;
        if n == 0 || n > 8 {
            return Err(anyhow!("gob: encoded unsigned integer out of range"));
        }
        Ok(self.take(n)?.iter().fold(0u64, |accumulator, x| (accumulator << 8) | *x as u64))
    }

    fn int(&mut self) -> Result<i64> {
        let unsigned = self.uint()?;
        Ok(if unsigned & 1 != 0 { !(unsigned >> 1) as i64 } else { (unsigned >> 1) as i64 })
    }

    fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.uint()? as usize;
        Ok(self.take(n)?.to_vec())
    }

    fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.bytes()?).to_string())
    }

    // walk reads a struct body: for every field present it calls `f(field index, body)`.
    fn walk(&mut self, mut f: impl FnMut(i64, &mut Self) -> Result<()>) -> Result<()> {
        let mut index: i64 = -1;
        loop {
            let delta = self.uint()?;
            if delta == 0 {
                return Ok(());
            }
            index += delta as i64;
            f(index, self)?;
        }
    }

    fn common(&mut self) -> Result<(String, i64)> {
        let (mut name, mut id) = (String::new(), 0);
        self.walk(|index, cursor| {
            match index {
                0 => name = cursor.string()?,
                1 => id = cursor.int()?,
                _ => return Err(anyhow!("gob: bad CommonType")),
            }
            Ok(())
        })?;
        Ok((name, id))
    }

    fn fields(&mut self) -> Result<Vec<(String, i64)>> {
        let n = self.uint()? as usize;
        let mut out = Vec::new();
        for _ in 0..n.min(self.remaining.len()) {
            let (mut name, mut id) = (String::new(), 0);
            self.walk(|index, cursor| {
                match index {
                    0 => name = cursor.string()?,
                    _ => id = cursor.int()?,
                }
                Ok(())
            })?;
            out.push((name, id));
        }
        Ok(out)
    }

    fn slice_def(&mut self) -> Result<Def> {
        let mut element = 0;
        self.walk(|index, cursor| {
            match index {
                0 => drop(cursor.common()?),
                1 => element = cursor.int()?,
                _ => return Err(anyhow!("gob: bad sliceType")),
            }
            Ok(())
        })?;
        Ok(Def::Slice(element))
    }

    fn map_def(&mut self) -> Result<Def> {
        let (mut key, mut element) = (0, 0);
        self.walk(|index, cursor| {
            match index {
                0 => drop(cursor.common()?),
                1 => key = cursor.int()?,
                2 => element = cursor.int()?,
                _ => return Err(anyhow!("gob: bad mapType")),
            }
            Ok(())
        })?;
        Ok(Def::Map(key, element))
    }

    fn struct_def(&mut self) -> Result<Def> {
        let mut fields = Vec::new();
        self.walk(|index, cursor| {
            match index {
                0 => drop(cursor.common()?),
                1 => fields = cursor.fields()?,
                _ => return Err(anyhow!("gob: bad structType")),
            }
            Ok(())
        })?;
        Ok(Def::Struct(fields))
    }

    // def parses the wireType struct that follows a negative type id.
    fn def(&mut self) -> Result<Def> {
        let mut found = None;
        self.walk(|kind, cursor| {
            found = Some(match kind {
                1 => cursor.slice_def()?,
                2 => cursor.struct_def()?,
                3 => cursor.map_def()?,
                _ => return Err(anyhow!("gob: unsupported type definition")),
            });
            Ok(())
        })?;
        found.ok_or_else(|| anyhow!("gob: empty type definition"))
    }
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
            let mut cursor = Cursor::new(&body);
            let id = cursor.int()?;
            if id < 0 {
                let def = cursor.def()?;
                self.defs.insert(-id, def);
                continue;
            }
            if !matches!(self.defs.get(&id), Some(Def::Struct(_))) {
                cursor.uint()?;
            }
            return self.read_val(id, &mut cursor, 0);
        }
    }

    fn read_val(&self, id: i64, cursor: &mut Cursor<'_>, depth: u32) -> Result<Val> {
        if depth > 32 {
            return Err(anyhow!("gob: type too deep"));
        }
        Ok(match id {
            1 => Val::Bool(cursor.uint()? != 0),
            2 => Val::Int(cursor.int()?),
            3 => Val::Uint(cursor.uint()?),
            4 => Val::Float(f64::from_bits(cursor.uint()?.swap_bytes())),
            5 => Val::Bytes(cursor.bytes()?),
            6 => Val::Str(cursor.string()?),
            _ => self.read_composite(id, cursor, depth)?,
        })
    }

    fn read_composite(&self, id: i64, cursor: &mut Cursor<'_>, depth: u32) -> Result<Val> {
        match self.defs.get(&id) {
            Some(Def::Slice(element)) => {
                let n = cursor.uint()? as usize;
                let mut list = Vec::new();
                for _ in 0..n.min(cursor.remaining.len()) {
                    list.push(self.read_val(*element, cursor, depth + 1)?);
                }
                Ok(Val::List(list))
            }
            Some(Def::Map(k, element)) => {
                let n = cursor.uint()? as usize;
                let mut map = Vec::new();
                for _ in 0..n.min(cursor.remaining.len()) {
                    map.push((self.read_val(*k, cursor, depth + 1)?, self.read_val(*element, cursor, depth + 1)?));
                }
                Ok(Val::Map(map))
            }
            Some(Def::Struct(f)) => {
                let mut out = Vec::new();
                cursor.walk(|i, cursor| {
                    let (name, fid) = f.get(i as usize).ok_or_else(|| anyhow!("gob: bad field number {i}"))?;
                    out.push((name.clone(), self.read_val(*fid, cursor, depth + 1)?));
                    Ok(())
                })?;
                Ok(Val::Struct(out))
            }
            None => Err(anyhow!("gob: unknown type id {id}")),
        }
    }
}

// ---- serde_json <-> gob values, for the types known by name ----


fn st(name: &'static str, f: Vec<(&'static str, &'static str, Schema)>) -> Schema {
    Schema::Struct(name, f)
}

fn list(element: Schema) -> Schema {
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

fn json_bytes(value: &Value) -> Vec<u8> {
    value.as_array().map(|array| array.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect()).unwrap_or_default()
}

fn json_list(element: &Schema, value: &Value) -> Result<Vec<Val>> {
    value.as_array().map(std::vec::Vec::as_slice).unwrap_or(&[]).iter().map(|x| to_val(element, x)).collect()
}

fn json_fields(f: &[(&'static str, &'static str, Schema)], value: &Value) -> Result<Vec<(String, Val)>> {
    f.iter().map(|(go, js, field_schema)| to_val(field_schema, &value[*js]).map(|x| (go.to_string(), x))).collect()
}

/// to_val converts the JSON form of a Rust value into a gob value of type `s` (null and missing members are zero).
pub(crate) fn to_val(schema: &Schema, value: &Value) -> Result<Val> {
    Ok(match schema {
        Schema::Int => Val::Int(value.as_i64().unwrap_or(0)),
        Schema::Uint => Val::Uint(value.as_u64().unwrap_or(0)),
        Schema::Str => Val::Str(value.as_str().unwrap_or("").to_string()),
        Schema::Bytes => Val::Bytes(json_bytes(value)),
        Schema::Slice(element) => Val::List(json_list(element, value)?),
        Schema::Map(k, element) => Val::Map(map_pairs(k, element, value)?),
        Schema::Struct(_, f) => Val::Struct(json_fields(f, value)?),
    })
}

fn map_pairs(k: &Schema, element: &Schema, value: &Value) -> Result<Vec<(Val, Val)>> {
    let Some(object) = value.as_object() else { return Ok(Vec::new()) };
    object.iter().map(|(key, x)| Ok((to_val(k, &Value::String(key.clone()))?, to_val(element, x)?))).collect()
}

fn zero_json(schema: &Schema) -> Value {
    match schema {
        Schema::Int | Schema::Uint => Value::from(0),
        Schema::Str => Value::String(String::new()),
        Schema::Bytes | Schema::Slice(_) => Value::Array(Vec::new()),
        Schema::Map(..) => Value::Object(Default::default()),
        Schema::Struct(_, f) => Value::Object(f.iter().map(|(_, js, field_schema)| (js.to_string(), zero_json(field_schema))).collect()),
    }
}

fn struct_json(f: &[(&'static str, &'static str, Schema)], values: &[(String, Val)]) -> Value {
    Value::Object(f.iter().map(|(go, js, field_schema)| {
        let x = values.iter().find(|(n, _)| n == go).map(|(_, x)| from_val(field_schema, x));
        (js.to_string(), x.unwrap_or_else(|| zero_json(field_schema)))
    }).collect())
}

/// from_val converts a decoded gob value into the JSON form of the Rust type `s` describes (absent members are zero).
pub(crate) fn from_val(schema: &Schema, value: &Val) -> Value {
    match (schema, value) {
        (Schema::Int, Val::Int(i)) => Value::from(*i),
        (Schema::Int, Val::Uint(number)) => Value::from(*number as i64),
        (Schema::Uint, Val::Uint(number)) => Value::from(*number),
        (Schema::Uint, Val::Int(i)) => Value::from((*i).max(0) as u64),
        (Schema::Str, Val::Str(x)) => Value::String(x.clone()),
        (Schema::Bytes, Val::Bytes(x)) => Value::Array(x.iter().map(|byte| Value::from(*byte)).collect()),
        (Schema::Slice(element), Val::List(list)) => Value::Array(list.iter().map(|x| from_val(element, x)).collect()),
        (Schema::Map(k, element), Val::Map(map)) => map_json(k, element, map),
        (Schema::Struct(_, f), Val::Struct(values)) => struct_json(f, values),
        _ => zero_json(schema),
    }
}

fn map_json(k: &Schema, element: &Schema, map: &[(Val, Val)]) -> Value {
    Value::Object(map.iter().filter_map(|(key, x)| match from_val(k, key) {
        Value::String(name) => Some((name, from_val(element, x))),
        _ => None,
    }).collect())
}

/// encode_value is the gob bytes of `v` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn encode_value<T: serde::Serialize + ?Sized>(enc: &mut Encoder, item: &T) -> Option<Result<Vec<u8>>> {
    let schema = schema_for(std::any::type_name::<T>())?;
    let json = match serde_json::to_value(item) {
        Ok(j) => j,
        Err(error) => return Some(Err(anyhow!("gob: encode: {error}"))),
    };
    Some(to_val(&schema, &json).and_then(|value| enc.encode(&schema, &value)))
}

/// decode_value reads the next gob value as `T` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn decode_value<T: serde::de::DeserializeOwned, R: Read>(dec: &mut Decoder, reader: &mut R) -> Option<Result<T>> {
    let schema = schema_for(std::any::type_name::<T>())?;
    let json = match dec.decode(reader) {
        Ok(value) => from_val(&schema, &value),
        Err(error) => return Some(Err(error)),
    };
    Some(serde_json::from_value(json).map_err(|error| anyhow!("gob: decode: {error}")))
}
