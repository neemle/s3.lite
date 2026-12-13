use s3lite_stored_model::{DataDirectory, Journal, MetadataError, Removal, VersionEntry, VersionId};

use super::inline;

fn refers(journal: &Journal, data_dir: &DataDirectory) -> bool {
    journal
        .versions
        .iter()
        .any(|entry| entry.version.data_dir().as_ref() == Some(data_dir))
}

fn take(journal: &mut Journal, id: VersionId) -> Option<VersionEntry> {
    let at = journal.versions.iter().position(|entry| entry.version.id() == id)?;
    Some(journal.versions.remove(at))
}

fn drop_inline(journal: &mut Journal, old: &VersionEntry) {
    inline::forget(journal, &inline::id_key(old.version.id()));
    if let Some(data_dir) = old.version.data_dir().filter(|data_dir| !refers(journal, data_dir)) {
        inline::forget(journal, &inline::data_dir_key(&data_dir));
    }
}

fn insert(journal: &mut Journal, entry: VersionEntry) {
    let newer = entry.version.modified_ns();
    let at = journal
        .versions
        .iter()
        .position(|old| old.version.modified_ns() <= newer);
    journal.versions.insert(at.unwrap_or(journal.versions.len()), entry);
}

pub(crate) fn add(journal: &mut Journal, entry: VersionEntry, max_versions: usize) -> Result<(), MetadataError> {
    let id = entry.version.id();
    if journal.find(id).is_none() && journal.versions.len() >= max_versions {
        return Err(MetadataError::TooManyVersions);
    }
    let replaced = take(journal, id);
    let data_dir = entry.version.data_dir();
    insert(journal, entry);
    if let Some(old) = replaced.filter(|old| old.version.data_dir() != data_dir) {
        drop_inline(journal, &old);
    }
    Ok(())
}

pub(crate) fn remove(journal: &mut Journal, id: VersionId) -> Option<Removal> {
    let entry = take(journal, id)?;
    drop_inline(journal, &entry);
    let owned = entry.version.data_dir().filter(|_| !entry.flags.inline_data);
    let unreferenced_data_dir = owned.filter(|data_dir| !refers(journal, data_dir));
    Some(Removal {
        entry,
        unreferenced_data_dir,
    })
}
