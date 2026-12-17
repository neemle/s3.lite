use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::Entries;

/// The entry of `key` set to `value`: an entry that is there keeps its place, a new one comes last. A map with no entry
/// is made when the first one is set.
pub(crate) fn put(entries: &mut Option<Entries>, key: Vec<u8>, value: Vec<u8>) {
    let held = entries.get_or_insert_default();
    match held.iter_mut().find(|(name, _)| *name == key) {
        Some(found) => found.1 = value,
        None => held.push((key, value)),
    }
}

/// The entry of a text key the server holds as a string: written to the record it is the bytes the string stands for.
pub(crate) fn put_text(entries: &mut Option<Entries>, key: &str, value: Vec<u8>) {
    put(entries, wire_string_to_bytes(key).into_owned(), value);
}

/// Takes out the entry that `find` points to, the last entry taking its place as a removal from the server's map does.
pub(crate) fn swap_remove_by(entries: &mut Option<Entries>, find: impl Fn(&[(Vec<u8>, Vec<u8>)]) -> Option<usize>) {
    let removed = entries
        .as_mut()
        .and_then(|held| find(held.as_slice()).map(|at| held.swap_remove(at)));
    drop(removed);
}

/// Takes out the entry of the key, the last entry taking its place.
pub(crate) fn swap_remove(entries: &mut Option<Entries>, key: &[u8]) {
    swap_remove_by(entries, |held| held.iter().position(|(name, _)| name == key));
}
