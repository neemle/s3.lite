use s3lite_stored_model::{DeleteMarker, Journal, MetadataError, ObjectVersion, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{FileInfo, delete_state_entries};

use crate::format::V1MetadataFormat;
use crate::rules::{order, validity};
use crate::write::entries::put_text;
use crate::write::failure;

/// What a delete asks for: the version, the delete itself and the marker it leaves where it asks for one.
pub(super) struct Target<'info> {
    pub(super) id: VersionId,
    pub(super) info: &'info FileInfo,
    /// The delete changes the replication or purge state of the version and leaves it.
    pub(super) update: bool,
    pub(super) marker: Option<VersionEntry>,
}

/// The version as the server reads it: a version that cannot be read is no version to change.
pub(super) fn readable(entry: &VersionEntry) -> anyhow::Result<&Version> {
    match &entry.version {
        Version::Unreadable(unreadable) => Err(failure(unreadable.reason.clone())),
        version => Ok(version),
    }
}

/// Puts an object a delete changed in the place of the entry at `at`, sorted as the server sorts it. The object is listed
/// under the id of its body: where that is another id than the entry was listed under, and another version has it, the two
/// would be one id for two versions, and the change is refused.
pub(super) fn replace_object(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    at: usize,
    object: Box<ObjectVersion>,
) -> anyhow::Result<()> {
    let entry = format.sealer().changed_object(object, journal.versions[at].writer_stamp);
    relist(journal, at, entry)
}

/// Puts the changed entry in the place of the one at `at`; refused where it would be listed under an id another version has.
fn relist(journal: &mut Journal, at: usize, entry: VersionEntry) -> anyhow::Result<()> {
    let relisted = entry.listed.id != journal.versions[at].listed.id;
    if relisted && journal.versions.iter().any(|held| held.listed.id == entry.listed.id) {
        return Err(anyhow::anyhow!("the version cannot be listed under the id of its body: another version has it"));
    }
    order::put_at(journal, at, entry);
    Ok(())
}

/// Puts a delete marker a delete changed in the place of the entry at `at`, sorted as the server sorts it. A marker is
/// listed under the id of its body as an object is, and is refused the same way.
pub(super) fn replace_marker(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    at: usize,
    marker: DeleteMarker,
) -> anyhow::Result<()> {
    let entry = format.sealer().changed_marker(marker, journal.versions[at].writer_stamp);
    relist(journal, at, entry)
}

/// The delete marker a delete leaves, with the state of replication it carries; none when it leaves none.
pub(super) fn marker(format: &V1MetadataFormat, info: &FileInfo, id: VersionId) -> anyhow::Result<Option<VersionEntry>> {
    if !info.deleted {
        return Ok(None);
    }
    let mut marker = DeleteMarker::new(id, info.mod_time.unix_nanos());
    validity::modified(marker.modified_ns).map_err(failure)?;
    for (key, value) in delete_state_entries(info) {
        put_text(&mut marker.system, &key, value);
    }
    let entry = format.sealer().rewrite(Version::DeleteMarker(marker), format.writer_stamp);
    entry.map(Some).map_err(failure)
}

/// Inserts a version beside the others, as the server does. The marker of a delete is valid by then: it was made with a
/// time, and the free version of a tiered object is checked before it is made.
pub(super) fn insert_entry(format: &V1MetadataFormat, journal: &mut Journal, entry: VersionEntry) -> anyhow::Result<()> {
    order::insert_new(journal, entry, format.max_versions).map_err(failure)
}

/// Inserts the marker of a delete. A delete that leaves no marker has nothing to insert: it is never asked to, because the
/// server inserts only where the delete is of a marker (a delete that is no delete leaves the version in place and records
/// its state instead).
pub(super) fn insert(format: &V1MetadataFormat, journal: &mut Journal, marker: Option<VersionEntry>) -> anyhow::Result<()> {
    marker.into_iter().try_for_each(|entry| insert_entry(format, journal, entry))
}

/// The object the entry at `at` holds; an entry that says it holds one and does not is corrupt.
pub(super) fn object_at(journal: &Journal, at: usize) -> anyhow::Result<ObjectVersion> {
    match readable(&journal.versions[at])? {
        Version::Object(object) => Ok(ObjectVersion::clone(object)),
        _ => Err(failure(MetadataError::Corrupt("header"))),
    }
}
