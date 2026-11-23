use anyhow::{Result, anyhow};
use std::collections::HashMap;
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::def::Def;

/// A read position in one gob message body: the primitives consume from the front and advance it.
pub(super) struct Cursor<'a> {
    pub(super) remaining: &'a [u8],
}

impl<'a> Cursor<'a> {
pub(super) fn new(body: &'a [u8]) -> Self {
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

pub(super) fn uint(&mut self) -> Result<u64> {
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

pub(super) fn int(&mut self) -> Result<i64> {
        let unsigned = self.uint()?;
        Ok(if unsigned & 1 != 0 { !(unsigned >> 1) as i64 } else { (unsigned >> 1) as i64 })
    }

pub(super) fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.uint()? as usize;
        Ok(self.take(n)?.to_vec())
    }

pub(super) fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.bytes()?).to_string())
    }

// walk reads a struct body: for every field present it calls `f(field index, body)`.
    pub(super) fn walk(&mut self, mut f: impl FnMut(i64, &mut Self) -> Result<()>) -> Result<()> {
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

pub(super) fn fields(&mut self) -> Result<Vec<(String, i64)>> {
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
    pub(super) fn def(&mut self) -> Result<Def> {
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
