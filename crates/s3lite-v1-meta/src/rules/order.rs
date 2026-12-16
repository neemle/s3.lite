use s3lite_stored_model::{
    DataDirectory, Journal, MetadataError, Removal, Version, VersionEntry, VersionId, VersionKind,
};

use super::inline;
use super::rank::Header;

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

fn replace(journal: &mut Journal, at: usize, entry: VersionEntry) {
    let old = std::mem::replace(&mut journal.versions[at], entry);
    let new = &journal.versions[at];
    let retimed = new.listed.modified_ns != old.listed.modified_ns;
    let rewritten = new.version.data_dir() != old.version.data_dir();
    if retimed {
        journal
            .versions
            .sort_by(|first, second| Header::of(first).full_order(&Header::of(second)));
    }
    if rewritten {
        drop_inline(journal, &old);
    }
}

pub(crate) fn add(journal: &mut Journal, entry: VersionEntry, max_versions: usize) -> Result<(), MetadataError> {
    let id = entry.listed.id;
    match journal.versions.iter().position(|old| old.listed.id == id) {
        Some(at) => replace(journal, at, entry),
        None if journal.versions.len() >= max_versions => return Err(MetadataError::TooManyVersions),
        None => insert(journal, entry),
    }
    Ok(())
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
