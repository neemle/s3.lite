use s3lite_stored_model::{DataDirectory, Journal, MetadataError, Removal, Version, VersionEntry, VersionId};

use super::inline;
use super::rank::Header;

fn refers(journal: &Journal, data_dir: &DataDirectory) -> bool {
    journal
        .versions
        .iter()
        .any(|entry| entry.version.data_dir().as_ref() == Some(data_dir))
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

fn replace(journal: &mut Journal, at: usize, entry: VersionEntry) {
    let old = std::mem::replace(&mut journal.versions[at], entry);
    let new = &journal.versions[at].version;
    let (retimed, rewritten) = (
        new.modified_ns() != old.version.modified_ns(),
        new.data_dir() != old.version.data_dir(),
    );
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
    let id = entry.version.id();
    match journal.versions.iter().position(|old| old.version.id() == id) {
        Some(at) => replace(journal, at, entry),
        None if journal.versions.len() >= max_versions => return Err(MetadataError::TooManyVersions),
        None => insert(journal, entry),
    }
    Ok(())
}

fn damage(version: &Version) -> Result<(), MetadataError> {
    match version {
        Version::Unreadable(unreadable) => Err(unreadable.reason),
        _ => Ok(()),
    }
}

fn owned_directory(journal: &Journal, at: usize) -> Result<Option<DataDirectory>, MetadataError> {
    let entry = &journal.versions[at];
    damage(&entry.version)?;
    let owned = entry.version.data_dir().filter(|_| !entry.flags.inline_data);
    if owned.is_some() {
        journal.versions.iter().try_for_each(|other| damage(&other.version))?;
    }
    Ok(owned)
}

pub(crate) fn remove(journal: &mut Journal, id: VersionId) -> Result<Option<Removal>, MetadataError> {
    let Some(at) = journal.versions.iter().position(|entry| entry.version.id() == id) else {
        return Ok(None);
    };
    let owned = owned_directory(journal, at)?;
    let entry = journal.versions.remove(at);
    drop_inline(journal, &entry);
    let unreferenced_data_dir = owned.filter(|data_dir| !refers(journal, data_dir));
    Ok(Some(Removal {
        entry,
        unreferenced_data_dir,
    }))
}
