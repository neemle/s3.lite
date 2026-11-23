use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::schema::Schema;
use crate::gob::wire::val::Val;
use crate::gob::wire::constants::FIRST_USER_ID;
use crate::gob::wire::put_result::{basic_id, children, message, put_bytes, put_common, put_int, put_uint, put_val, type_name};

// ---- encoder ----

/// Encoder keeps the types it has sent, like a `gob.Encoder`: the first value of a type is preceded by its definition.
#[derive(Default)]
pub(crate) struct Encoder {
    pub(super) ids: Vec<(String, i64)>,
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
