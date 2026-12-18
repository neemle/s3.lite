//! The deletes of a drive: the versions of a `FileInfo` taken out of a record, or changed as the server changes them to
//! keep the state of a replication or a tier, done on the journal of the codec.
mod rename;
mod shared;
mod target;
mod tier;
mod versions;

use s3lite_ports::ports::metadata::Deleted;
use s3lite_stored_model::{Journal, VersionEntry, VersionId, VersionKind};
use s3lite_types::cmd::{FileInfo, StorageError, delete_target_bytes, needs_version_update};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

use crate::format::V1MetadataFormat;
use crate::rules::inline;
use crate::wire::{container, entry};
use crate::write::{failure, identifier};
pub(crate) use rename::with_renamed_version;
use target::Target;

/// Takes the version of `info` out of the journal, or changes it; the data directory the version leaves behind, empty
/// when it leaves none. The inline data a version had under its own id goes with it, whether or not another version
/// still keeps its data in the same directory, unless a version that is left can reach it.
pub(crate) fn delete_version(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo) -> anyhow::Result<String> {
    let id = VersionId(delete_target_bytes(&mut info.clone())?);
    // what the versions that go were looked up by besides the id they are listed under
    let bodies: Vec<VersionId> = journal
        .versions
        .iter()
        .filter(|entry| entry.listed.id == id && entry.version.id() != id)
        .map(|entry| entry.version.id())
        .collect();
    let data_dir = remove_version(format, journal, info, id)?;
    // a marker that takes the id of the object it replaces does not keep the object (nor its shard) there
    let kept = |entry: &VersionEntry| entry.listed.id == id && entry.listed.kind == VersionKind::Object;
    if !data_dir.is_empty() || !journal.versions.iter().any(kept) {
        drop_inline_data(journal, info, &data_dir);
        drop_body_data(journal, id, &bodies);
    }
    Ok(data_dir)
}

fn remove_version(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo, id: VersionId) -> anyhow::Result<String> {
    if info.tier_free_version() {
        tier::check_free_version(format, journal, id, info)?;
    }
    if info.expire_restored {
        return tier::expire_restored(format, journal, info, id);
    }
    let target = Target {
        id,
        info,
        update: needs_version_update(info),
        marker: target::marker(format, info, id)?,
    };
    if let Some(data_dir) = versions::delete_matching(format, journal, &target)? {
        return Ok(data_dir);
    }
    if let Some(data_dir) = tier::delete_object(format, journal, &target)? {
        return Ok(data_dir);
    }
    if info.deleted {
        target::insert(format, journal, target.marker)?;
        return Ok(String::new());
    }
    Err(StorageError::FileVersionNotFound.into())
}

/// Drops the inline data a deleted version had: under its id, in the form the writer keys it, and under the data directory it
/// left. A shard stays where a version that is left can reach it by any lookup it makes (`inline::reached`).
pub(super) fn drop_inline_data(journal: &mut Journal, info: &FileInfo, data_dir: &str) {
    let requested = if info.version_id.is_empty() { NULL_VERSION_ID } else { info.version_id.as_str() };
    let parsed = identifier(requested).ok().map(VersionId);
    let key = parsed.map_or_else(|| requested.as_bytes().to_vec(), inline::id_key);
    let kept_by_id = inline::reached(journal, &key, parsed);
    let kept_in_dir = !data_dir.is_empty() && inline::reached(journal, data_dir.as_bytes(), parsed);
    let before = journal.inline.len();
    journal
        .inline
        .retain(|item| (kept_by_id || item.key != key) && (kept_in_dir || item.key != data_dir.as_bytes()));
    if journal.inline.len() != before {
        // the server writes the section again from the entries that are left
        journal.inline_tail.clear();
    }
}

/// Drops the inline data a deleted version had under the ids of its bodies, which are no ids it was listed under.
fn drop_body_data(journal: &mut Journal, listed: VersionId, bodies: &[VersionId]) {
    for body in bodies {
        let key = inline::id_key(*body);
        if !inline::reached(journal, &key, Some(listed)) {
            inline::forget(journal, &key);
        }
    }
}

fn missing(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref::<StorageError>(), Some(StorageError::FileVersionNotFound))
}

pub(crate) fn without_versions(
    format: &V1MetadataFormat,
    record: &[u8],
    infos: &[FileInfo],
    skip_missing: bool,
) -> anyhow::Result<Deleted> {
    let mut journal = container::decode(&format.sealer(), record).map_err(failure)?;
    entry::admitted(&format.naming, &mut journal.versions);
    let mut data_dirs = Vec::new();
    for info in infos {
        let data_dir = match delete_version(format, &mut journal, info) {
            Ok(data_dir) => data_dir,
            // a version that is not there is nothing to delete, unless the delete is to leave a marker of it
            Err(error) if skip_missing && !info.deleted && missing(&error) => continue,
            Err(error) => return Err(error),
        };
        if !data_dir.is_empty() {
            data_dirs.push(data_dir);
        }
    }
    let record = (!journal.versions.is_empty()).then(|| container::encode(&format.naming, &journal));
    Ok(Deleted { record, data_dirs })
}
