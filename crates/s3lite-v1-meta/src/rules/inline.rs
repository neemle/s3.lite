use s3lite_stored_model::{DataDirectory, InlineData, Journal, Version, VersionEntry, VersionId};

use crate::body;

fn uuid_text(bytes: &[u8; 16]) -> Vec<u8> {
    let mut text = Vec::with_capacity(36);
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push(b'-');
        }
        text.extend_from_slice(format!("{byte:02x}").as_bytes());
    }
    text
}

pub(crate) fn id_key(id: VersionId) -> Vec<u8> {
    if id == VersionId::default() {
        b"null".to_vec()
    } else {
        uuid_text(&id.0)
    }
}

pub(crate) fn data_dir_key(data_dir: &DataDirectory) -> Vec<u8> {
    match data_dir {
        DataDirectory::Id(data_dir) => uuid_text(&data_dir.0),
        DataDirectory::Named(name) => name.clone(),
    }
}

pub(crate) fn forget(journal: &mut Journal, key: &[u8]) {
    journal.inline.retain(|item| item.key != key);
}

fn find<'journal>(journal: &'journal Journal, key: &[u8]) -> Option<&'journal [u8]> {
    journal
        .inline
        .iter()
        .find(|item| item.key == key)
        .map(|item| item.shard.as_slice())
}

pub(crate) fn shard(journal: &Journal, id: VersionId) -> Option<&[u8]> {
    let by_id = find(journal, &id_key(id));
    if by_id.is_some_and(|shard| !shard.is_empty()) {
        return by_id;
    }
    match journal.find(id).and_then(|entry| entry.version.data_dir()) {
        Some(data_dir) => find(journal, &data_dir_key(&data_dir)),
        None => by_id,
    }
}

pub(crate) fn set_shard(journal: &mut Journal, id: VersionId, shard: Vec<u8>) {
    set_keyed(journal, id_key(id), shard);
}

/// Sets the data kept under the key, a new key coming last.
pub(crate) fn set_keyed(journal: &mut Journal, key: Vec<u8>, shard: Vec<u8>) {
    match journal.inline.iter_mut().find(|item| item.key == key) {
        Some(item) => item.shard = shard,
        None => journal.inline.push(InlineData { key, shard }),
    }
}

/// The ids a lookup of the entry starts from: the id it is listed under, which `shard` is asked for, and the id of its
/// body, which a read of its data asks for.
fn lookup_ids(entry: &VersionEntry) -> Vec<VersionId> {
    let mut ids = vec![entry.listed.id];
    if entry.version.id() != entry.listed.id {
        ids.push(entry.version.id());
    }
    ids
}

fn names_dir(entry: &VersionEntry, key: &[u8]) -> bool {
    entry.version.data_dir().is_some_and(|held| data_dir_key(&held) == key)
}

fn has_shard(journal: &Journal, id: VersionId) -> bool {
    kept(journal, &id_key(id)).is_some()
}

/// Whether the body of a version of the first form names itself by the key: the reader of such a version asks for the shard by
/// the `VersionID` its body holds, as it is written or as the id it spells.
fn named_by_body(entry: &VersionEntry, key: &[u8]) -> bool {
    let Version::Legacy(legacy) = &entry.version else {
        return false;
    };
    let text = body::legacy_version_id(&legacy.body);
    let spelled = std::str::from_utf8(&text).ok().and_then(|text| uuid::Uuid::parse_str(text).ok());
    !text.is_empty() && (text == key || spelled.is_some_and(|id| uuid_text(id.as_bytes()) == key))
}

/// Whether a lookup of the entry, by any of the ids it starts from, can end at the shard under the key: it asks for that
/// key, or it has no shard of its own and falls through to the data directory that is the key.
pub(crate) fn reaches(journal: &Journal, entry: &VersionEntry, key: &[u8]) -> bool {
    let through = names_dir(entry, key);
    named_by_body(entry, key)
        || lookup_ids(entry)
            .into_iter()
            .any(|id| id_key(id) == key || (through && !has_shard(journal, id)))
}

/// Whether a version other than the ones listed under `except` can reach the shard under the key. Whether a shard goes
/// with a version that goes, or is replaced, is told by this and nothing else.
pub(crate) fn reached(journal: &Journal, key: &[u8], except: Option<VersionId>) -> bool {
    journal
        .versions
        .iter()
        .filter(|entry| Some(entry.listed.id) != except)
        .any(|entry| reaches(journal, entry, key))
}

/// Whether a write of the version `own` is to be refused: the shard under the key is read by another version, and the
/// write does not carry the same bytes (a write of the same bytes changes nothing for the versions that read it).
pub(crate) fn guarded(journal: &Journal, key: &[u8], own: Option<VersionId>, incoming: Option<&[u8]>) -> bool {
    let held = kept(journal, key);
    (held.is_some() || incoming.is_some()) && incoming != held && reached(journal, key, own)
}

/// Puts back the entries of `held` that the journal has lost and a version of it reads by some lookup.
pub(crate) fn restored(journal: &mut Journal, held: &[InlineData], ignoring: Option<VersionId>) {
    for item in held {
        if find(journal, &item.key).is_none() && reached(journal, &item.key, ignoring) {
            journal.inline.push(item.clone());
            journal.inline_tail.clear();
        }
    }
}

/// The shard kept under the key, when it is not empty.
pub(crate) fn kept<'journal>(journal: &'journal Journal, key: &[u8]) -> Option<&'journal [u8]> {
    find(journal, key).filter(|shard| !shard.is_empty())
}
