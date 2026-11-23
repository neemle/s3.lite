use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::val::Val;
use crate::gob::wire::put_result::{list, read_message};
use crate::gob::wire::def::Def;
use crate::gob::wire::cursor::Cursor;

/// Decoder state of a gob stream: the type definitions received so far.
#[derive(Default)]
pub struct Decoder {
    pub(super) defs: HashMap<i64, Def>,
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
