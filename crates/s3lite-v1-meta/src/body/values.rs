use std::collections::HashMap;
use std::collections::hash_map::Entry::{Occupied, Vacant};

use s3lite_msgp as msgp;
use s3lite_stored_model::{Entries, MetadataError};

use crate::wire::cursor::Cursor;

pub(super) fn list<'record, T>(
    cursor: &mut Cursor<'record>,
    item: impl Fn(&mut Cursor<'record>) -> Result<T, MetadataError>,
) -> Result<Vec<T>, MetadataError> {
    let count = cursor.array()?;
    (0..count).map(|_| item(cursor)).collect()
}

pub(super) fn nullable_list<'record, T>(
    cursor: &mut Cursor<'record>,
    item: impl Fn(&mut Cursor<'record>) -> Result<T, MetadataError>,
) -> Result<Option<Vec<T>>, MetadataError> {
    if cursor.nil() {
        Ok(None)
    } else {
        list(cursor, item).map(Some)
    }
}

pub(super) fn entries<'record>(
    cursor: &mut Cursor<'record>,
    value: impl Fn(&mut Cursor<'record>) -> Result<&'record [u8], MetadataError>,
) -> Result<Entries, MetadataError> {
    let count = cursor.map()?;
    let mut places: HashMap<&[u8], usize> = HashMap::new();
    (0..count).try_fold(Entries::new(), |mut found, _| {
        let (key, value) = (cursor.text()?, value(cursor)?.to_vec());
        match places.entry(key) {
            Occupied(place) => found[*place.get()].1 = value,
            Vacant(place) => {
                place.insert(found.len());
                found.push((key.to_vec(), value));
            }
        }
        Ok(found)
    })
}

pub(super) fn nullable_entries<'record>(
    cursor: &mut Cursor<'record>,
    value: impl Fn(&mut Cursor<'record>) -> Result<&'record [u8], MetadataError>,
) -> Result<Option<Entries>, MetadataError> {
    if cursor.nil() {
        Ok(None)
    } else {
        entries(cursor, value).map(Some)
    }
}

pub(super) fn append_list<T>(out: Vec<u8>, items: &[T], item: impl Fn(Vec<u8>, &T) -> Vec<u8>) -> Vec<u8> {
    let out = msgp::append_array_header(out, items.len() as u32);
    items.iter().fold(out, item)
}

pub(super) fn append_nullable_list<T>(
    out: Vec<u8>,
    items: Option<&Vec<T>>,
    item: impl Fn(Vec<u8>, &T) -> Vec<u8>,
) -> Vec<u8> {
    match items {
        Some(items) => append_list(out, items, item),
        None => msgp::append_nil(out),
    }
}

pub(super) fn append_entries(out: Vec<u8>, entries: Option<&Entries>, value: fn(Vec<u8>, &[u8]) -> Vec<u8>) -> Vec<u8> {
    let Some(entries) = entries else {
        return msgp::append_nil(out);
    };
    let out = msgp::append_map_header(out, entries.len() as u32);
    entries.iter().fold(out, |out, (key, item)| {
        value(msgp::append_string_from_bytes(out, key), item)
    })
}
