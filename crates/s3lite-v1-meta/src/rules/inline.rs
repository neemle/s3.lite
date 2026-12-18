use s3lite_stored_model::{DataDirectory, InlineData, Journal, VersionEntry, VersionId};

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

pub(super) fn forget(journal: &mut Journal, key: &[u8]) {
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
    find(journal, &id_key(id)).is_some_and(|shard| !shard.is_empty())
}

/// Whether a lookup of the entry, by any of the ids it starts from, can end at the shard under the key: it asks for that
/// key, or it has no shard of its own and falls through to the data directory that is the key.
pub(crate) fn reaches(journal: &Journal, entry: &VersionEntry, key: &[u8]) -> bool {
    let through = names_dir(entry, key);
    lookup_ids(entry)
        .into_iter()
        .any(|id| id_key(id) == key || (through && !has_shard(journal, id)))
}

/// Whether a version other than the ones listed under `except` can reach the shard under the key. Whether a shard goes
/// with a version that goes, or is copied for the versions that read it, is told by this and nothing else.
pub(crate) fn reached(journal: &Journal, key: &[u8], except: Option<VersionId>) -> bool {
    journal
        .versions
        .iter()
        .filter(|entry| Some(entry.listed.id) != except)
        .any(|entry| reaches(journal, entry, key))
}

/// Whether the entry looks up, or names as its data directory, the key.
fn uses(entry: &VersionEntry, key: &[u8]) -> bool {
    names_dir(entry, key) || lookup_ids(entry).into_iter().any(|id| id_key(id) == key)
}

/// Gives each version that reads the shard under the key through its data directory a shard of its own under each id it
/// looks up, the bytes it reads now, so that what is written under the key for another version does not become what it
/// reads. A key that another version looks up or names as its data directory (or that `incoming` names) is no place for
/// them: the key that is in the way is the error, and nothing is made then.
pub(crate) fn separate_readers(
    journal: &mut Journal,
    key: &[u8],
    own: Option<VersionId>,
    incoming: &[u8],
) -> Result<(), Vec<u8>> {
    let Some(shard) = find(journal, key).filter(|shard| !shard.is_empty()).map(<[u8]>::to_vec) else {
        return Ok(());
    };
    let mut gifts: Vec<Vec<u8>> = Vec::new();
    let others = |at: usize, target: &[u8]| {
        let free = |(other, entry): &(usize, &VersionEntry)| *other != at && Some(entry.listed.id) != own;
        journal.versions.iter().enumerate().filter(free).any(|(_, entry)| uses(entry, target))
    };
    for (at, entry) in journal.versions.iter().enumerate() {
        if Some(entry.listed.id) == own || !names_dir(entry, key) {
            continue;
        }
        for id in lookup_ids(entry).into_iter().filter(|id| !has_shard(journal, *id)) {
            // it has no shard under this key, so the key is not the one of the shard it reads
            let target = id_key(id);
            if target == incoming || others(at, &target) {
                return Err(target);
            }
            gifts.push(target);
        }
    }
    for target in gifts {
        set_keyed(journal, target, shard.clone());
    }
    Ok(())
}
