use s3lite_stored_model::Entries;

/// The entry of `key` set to `value`: an entry that is there keeps its place, a new one comes last. A map with no entry
/// is made when the first one is set.
pub(super) fn put(entries: &mut Option<Entries>, key: Vec<u8>, value: Vec<u8>) {
    let held = entries.get_or_insert_default();
    match held.iter_mut().find(|(name, _)| *name == key) {
        Some(found) => found.1 = value,
        None => held.push((key, value)),
    }
}
