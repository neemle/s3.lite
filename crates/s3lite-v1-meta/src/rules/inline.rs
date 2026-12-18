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

/// Whether the entry reads the shard under the key: it has none of its own under its id, and names the key as its data
/// directory, which is where `shard` looks next.
pub(crate) fn reads_through(journal: &Journal, entry: &VersionEntry, key: &[u8]) -> bool {
    let own = find(journal, &id_key(entry.version.id()));
    let names = entry.version.data_dir().is_some_and(|held| data_dir_key(&held) == key);
    names && own.is_none_or(<[u8]>::is_empty)
}

/// Gives each version that reads the shard under the key through its data directory a shard of its own under its id, the
/// bytes it reads now, so that what is written under the key for another version does not become what it reads.
pub(crate) fn separate_readers(journal: &mut Journal, key: &[u8], own: Option<VersionId>) {
    let Some(shard) = find(journal, key).filter(|shard| !shard.is_empty()).map(<[u8]>::to_vec) else {
        return;
    };
    let readers: Vec<VersionId> = journal
        .versions
        .iter()
        .filter(|entry| Some(entry.listed.id) != own && reads_through(journal, entry, key))
        .map(|entry| entry.version.id())
        .collect();
    for id in readers {
        set_keyed(journal, id_key(id), shard.clone());
    }
}
