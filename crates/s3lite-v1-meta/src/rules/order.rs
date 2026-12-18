use s3lite_stored_model::{
    DataDirectory, Journal, MetadataError, Removal, Version, VersionEntry, VersionId, VersionKind,
};

use super::inline;
use super::rank::Header;
use super::validity;

fn refers(journal: &Journal, data_dir: &DataDirectory) -> bool {
    journal
        .versions
        .iter()
        .any(|entry| entry.version.data_dir().as_ref() == Some(data_dir))
}

fn shares(entry: &VersionEntry, data_dir: &DataDirectory) -> bool {
    let counted = entry.listed.kind == VersionKind::Object && entry.flags.data_on_drive && !entry.flags.inline_data;
    counted && entry.version.data_dir().as_ref() == Some(data_dir)
}

fn drop_inline(journal: &mut Journal, old: &VersionEntry) {
    inline::forget(journal, &inline::id_key(old.listed.id));
    if let Some(data_dir) = old.version.data_dir().filter(|data_dir| !refers(journal, data_dir)) {
        inline::forget(journal, &inline::data_dir_key(&data_dir));
    }
}

fn insert(journal: &mut Journal, entry: VersionEntry) {
    let newer = entry.listed.modified_ns;
    let at = journal.versions.iter().position(|old| old.listed.modified_ns <= newer);
    journal.versions.insert(at.unwrap_or(journal.versions.len()), entry);
}

/// Puts the entry where its predecessor of the same id stood; a changed time sorts the whole list again. The entry that
/// was replaced is returned.
fn retime(journal: &mut Journal, at: usize, entry: VersionEntry) -> VersionEntry {
    let old = std::mem::replace(&mut journal.versions[at], entry);
    if journal.versions[at].listed.modified_ns != old.listed.modified_ns {
        journal
            .versions
            .sort_by(|first, second| Header::of(first).full_order(&Header::of(second)));
    }
    old
}

fn replace(journal: &mut Journal, at: usize, entry: VersionEntry) {
    let rewritten = entry.version.data_dir() != journal.versions[at].version.data_dir();
    let old = retime(journal, at, entry);
    if rewritten {
        drop_inline(journal, &old);
    }
}

fn replace_kept(journal: &mut Journal, at: usize, entry: VersionEntry) {
    retime(journal, at, entry);
}

type Replacing = fn(&mut Journal, usize, VersionEntry);

fn place(
    journal: &mut Journal,
    entry: VersionEntry,
    max_versions: usize,
    replacing: Replacing,
) -> Result<(), MetadataError> {
    let id = entry.listed.id;
    match journal.versions.iter().position(|old| old.listed.id == id) {
        Some(at) => replacing(journal, at, entry),
        None if journal.versions.len() >= max_versions => return Err(MetadataError::TooManyVersions),
        None => insert(journal, entry),
    }
    Ok(())
}

/// The server adds a version only when it holds one: an object or a marker of the time of a real instant, which a record
/// read from a drive that an update gave the epoch does not.
fn addable(entry: &VersionEntry) -> Result<(), MetadataError> {
    match entry.version {
        Version::Object(_) | Version::DeleteMarker(_) => validity::modified(entry.listed.modified_ns),
        _ => Ok(()),
    }
}

/// Adds the entry; the inline data of a version it replaces goes with the data directory the replacement leaves.
pub(crate) fn add(journal: &mut Journal, entry: VersionEntry, max_versions: usize) -> Result<(), MetadataError> {
    addable(&entry)?;
    place(journal, entry, max_versions, replace)
}

/// Puts the entry in the place of the version at `at`, whatever its id: a changed time sorts the list again.
pub(crate) fn put_at(journal: &mut Journal, at: usize, entry: VersionEntry) {
    retime(journal, at, entry);
}

/// Adds the entry as a write of metadata does: the version of the same id is replaced where it stands and everything of
/// the journal that is not the entry stays, inline data included.
pub(crate) fn put(journal: &mut Journal, entry: VersionEntry, max_versions: usize) -> Result<(), MetadataError> {
    place(journal, entry, max_versions, replace_kept)
}

fn owned_directory(entry: &VersionEntry) -> Result<Option<DataDirectory>, MetadataError> {
    if let Version::Unreadable(unreadable) = &entry.version {
        return Err(unreadable.reason.clone());
    }
    if entry.listed.kind != VersionKind::DeleteMarker && entry.version.kind() != entry.listed.kind {
        return Err(MetadataError::Corrupt("header"));
    }
    Ok(entry.version.data_dir().filter(|_| !entry.flags.inline_data))
}

/// Adds the entry as a new version beside any of the same id, as the server inserts a version: it goes before the first
/// version that is not newer, and the limit of versions holds.
pub(crate) fn insert_new(journal: &mut Journal, entry: VersionEntry, max_versions: usize) -> Result<(), MetadataError> {
    if journal.versions.len() >= max_versions {
        return Err(MetadataError::TooManyVersions);
    }
    insert(journal, entry);
    Ok(())
}

pub(crate) fn remove(journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError> {
    let Some(at) = journal.versions.iter().position(|entry| entry.listed.id == id) else {
        return Ok(None);
    };
    let owned = owned_directory(&journal.versions[at])?;
    let entry = journal.versions.remove(at);
    drop_inline(journal, &entry);
    let unreferenced_data_dir = owned.filter(|data_dir| !journal.versions.iter().any(|other| shares(other, data_dir)));
    Ok(Some(Removal {
        entry,
        unreferenced_data_dir,
    }))
}
