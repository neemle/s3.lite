//! The values of a version body, read the way the server's decoder reads them and written the way its encoder does.
use anyhow::Result;
use s3lite_msgp as msgp;

use super::accepted::{Field, Omit, SECTION, Shape, VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Scalar(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Vec<u8>, Value)>),
    Nil,
    Record(Vec<Option<Value>>),
}

type Read<'record> = Result<(Value, &'record [u8])>;

struct Decoder<'name> {
    section: &'name str,
}

fn name_of<'name>(field: &Field, section: &'name str) -> &'name str {
    if field.name == SECTION { section } else { field.name }
}

/// Sets `key` of a map; a key that is there keeps its place.
fn insert(entries: &mut Vec<(Vec<u8>, Value)>, key: &[u8], value: Value) {
    match entries.iter_mut().find(|(known, _)| known == key) {
        Some(entry) => entry.1 = value,
        None => entries.push((key.to_vec(), value)),
    }
}

impl Decoder<'_> {
    fn value<'record>(&self, shape: Shape, previous: Option<Value>, bytes: &'record [u8]) -> Read<'record> {
        match shape {
            Shape::Leaf(read, _) => read(bytes).map(|(value, rest)| (Value::Scalar(value), rest)),
            Shape::Array(item) => self.array(*item, bytes),
            Shape::Map(value) => self.map(*value, bytes),
            Shape::Nilable(_) if msgp::is_nil(bytes) => msgp::read_nil_bytes(bytes).map(|rest| (Value::Nil, rest)),
            Shape::Nilable(value) => self.value(*value, None, bytes),
            Shape::Record(fields) => self.record(fields, previous, bytes),
        }
    }

    fn array<'record>(&self, item: Shape, bytes: &'record [u8]) -> Read<'record> {
        let (count, mut rest) = msgp::read_array_header_bytes(bytes)?;
        let mut items = Vec::new();
        for _ in 0..count {
            let (value, after) = self.value(item, None, rest)?;
            items.push(value);
            rest = after;
        }
        Ok((Value::Array(items), rest))
    }

    fn map<'record>(&self, value: Shape, bytes: &'record [u8]) -> Read<'record> {
        let (count, mut rest) = msgp::read_map_header_bytes(bytes)?;
        let mut entries = Vec::new();
        for _ in 0..count {
            let (key, after_key) = msgp::read_map_key_zc(rest)?;
            let (found, after) = self.value(value, None, after_key)?;
            insert(&mut entries, key, found);
            rest = after;
        }
        Ok((Value::Map(entries), rest))
    }

    /// A record read over an earlier one keeps the fields it does not name, save those that may be left out. A record
    /// that may be nil is never read over an earlier one: the server builds it anew, so the later replaces the first.
    fn record<'record>(
        &self,
        fields: &'static [Field],
        previous: Option<Value>,
        bytes: &'record [u8],
    ) -> Read<'record> {
        let (count, mut rest) = msgp::read_map_header_bytes(bytes)?;
        let mut slots = match previous {
            Some(Value::Record(slots)) => slots,
            _ => vec![None; fields.len()],
        };
        let mut seen = vec![false; fields.len()];
        for _ in 0..count {
            let (key, value) = msgp::read_map_key_zc(rest)?;
            let found = fields
                .iter()
                .position(|field| name_of(field, self.section).as_bytes() == key);
            rest = match found {
                Some(at) => {
                    seen[at] = true;
                    self.field(&fields[at], &mut slots[at], value)?
                }
                None => msgp::skip(value)?,
            };
        }
        let unseen = fields.iter().zip(seen).zip(slots.iter_mut());
        for ((field, seen), slot) in unseen {
            if !seen && field.omit != Omit::Never {
                *slot = None;
            }
        }
        Ok((Value::Record(slots), rest))
    }

    fn field<'record>(&self, field: &Field, slot: &mut Option<Value>, bytes: &'record [u8]) -> Result<&'record [u8]> {
        let (value, rest) = self.value(field.shape, slot.take(), bytes).map_err(|error| {
            if field.name == SECTION {
                return msgp::wrap_error(error, &[self.section]);
            }
            let contexts = field.context.iter();
            contexts.fold(error, |error, context| msgp::wrap_error(error, &[context]))
        })?;
        *slot = Some(value);
        Ok(rest)
    }
}

/// The body read over `previous` and its length, with the server's error for a body it refuses.
pub(crate) fn read(record: &[u8], section: &str, previous: Option<Value>) -> Result<(Value, usize)> {
    let decoder = Decoder { section };
    let (value, rest) = decoder.record(VERSION, previous, record)?;
    Ok((value, record.len() - rest.len()))
}

/// Refuses a body the server's decoder refuses, with its error.
pub(crate) fn check(record: &[u8], section: &str) -> Result<()> {
    read(record, section, None).map(|_| ())
}

fn left_out(field: &Field, slot: Option<&Value>) -> bool {
    match field.omit {
        Omit::Never => false,
        Omit::Absent => matches!(slot, None | Some(Value::Nil)),
        Omit::Empty => match (field.shape, slot) {
            (Shape::Leaf(_, zero), Some(Value::Scalar(value))) => value == zero,
            _ => true,
        },
    }
}

fn append_record(out: Vec<u8>, fields: &[Field], value: Option<&Value>, section: &str) -> Vec<u8> {
    let slots = match value {
        Some(Value::Record(slots)) => slots.as_slice(),
        _ => &[],
    };
    let all = fields.iter().enumerate();
    let written: Vec<_> = all
        .map(|(at, field)| (field, slots.get(at).and_then(Option::as_ref)))
        .filter(|(field, slot)| !left_out(field, *slot))
        .collect();
    let out = msgp::append_map_header(out, written.len() as u32);
    written.into_iter().fold(out, |out, (field, slot)| {
        let out = msgp::append_string(out, name_of(field, section));
        append(out, field.shape, slot, section)
    })
}

fn append_array(out: Vec<u8>, item: Shape, value: Option<&Value>, section: &str) -> Vec<u8> {
    let items = match value {
        Some(Value::Array(items)) => items.as_slice(),
        _ => &[],
    };
    let out = msgp::append_array_header(out, items.len() as u32);
    items
        .iter()
        .fold(out, |out, found| append(out, item, Some(found), section))
}

fn append_map(out: Vec<u8>, inner: Shape, value: Option<&Value>, section: &str) -> Vec<u8> {
    let entries = match value {
        Some(Value::Map(entries)) => entries.as_slice(),
        _ => &[],
    };
    let out = msgp::append_map_header(out, entries.len() as u32);
    entries.iter().fold(out, |out, (key, found)| {
        let out = msgp::append_string_from_bytes(out, key);
        append(out, inner, Some(found), section)
    })
}

/// Writes a value of the given shape; an absent one is written as the zero of the shape.
pub(crate) fn append(mut out: Vec<u8>, shape: Shape, value: Option<&Value>, section: &str) -> Vec<u8> {
    match shape {
        Shape::Leaf(_, zero) => {
            let found = match value {
                Some(Value::Scalar(found)) => found.as_slice(),
                _ => zero,
            };
            out.extend_from_slice(found);
            out
        }
        Shape::Array(item) => append_array(out, *item, value, section),
        Shape::Map(inner) => append_map(out, *inner, value, section),
        Shape::Nilable(_) if matches!(value, None | Some(Value::Nil)) => msgp::append_nil(out),
        Shape::Nilable(inner) => append(out, *inner, value, section),
        Shape::Record(fields) => append_record(out, fields, value, section),
    }
}

fn position(fields: &[Field], name: &str) -> usize {
    let found = fields.iter().position(|field| field.name == name);
    found.unwrap_or(fields.len())
}

/// The value of a field of a record; nil is absent.
pub(crate) fn get<'value>(record: &'value Value, fields: &[Field], name: &str) -> Option<&'value Value> {
    let slots = match record {
        Value::Record(slots) => slots.as_slice(),
        _ => &[],
    };
    let slot = slots.get(position(fields, name)).and_then(Option::as_ref);
    slot.filter(|value| **value != Value::Nil)
}

pub(crate) fn get_mut<'value>(record: &'value mut Value, fields: &[Field], name: &str) -> Option<&'value mut Value> {
    let slots = match record {
        Value::Record(slots) => slots.as_mut_slice(),
        _ => &mut [],
    };
    let slot = slots.get_mut(position(fields, name)).and_then(Option::as_mut);
    slot.filter(|value| **value != Value::Nil)
}

/// Takes the value of a field of a record away.
pub(crate) fn clear(record: &mut Value, fields: &[Field], name: &str) {
    if let Some(value) = get_mut(record, fields, name) {
        *value = Value::Nil;
    }
}
