//! The delete of a version that stays or goes whole: a version of the first form, a delete marker, or the state of the
//! purge of an object.
use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::{Journal, MetadataError, Version, VersionId, VersionKind};
use s3lite_types::cmd::{delete_state_entries, purge_not_complete};
use s3lite_types::reloc::erasure::VERSION_PURGE_STATUS_KEY;

use super::target::{self, Target, readable};
use crate::format::V1MetadataFormat;
use crate::write::entries::put_text;
use crate::write::failure;

fn unexpected() -> anyhow::Error {
    failure(MetadataError::Corrupt("header"))
}

/// Removes the version of the first form at `at`; the data directory it had.
fn legacy(format: &V1MetadataFormat, journal: &mut Journal, at: usize, target: &Target<'_>) -> anyhow::Result<String> {
    let Version::Legacy(found) = readable(&journal.versions[at])? else {
        return Err(unexpected());
    };
    let data_dir = String::from_utf8_lossy(&found.object.data_dir).into_owned();
    journal.versions.remove(at);
    if target.info.deleted {
        target::insert(format, journal, target.marker.clone())?;
    }
    Ok(data_dir)
}

/// Records the state of replication on the delete marker at `at`, or removes it and leaves what the state asks for.
fn marker(format: &V1MetadataFormat, journal: &mut Journal, at: usize, target: &Target<'_>) -> anyhow::Result<String> {
    let info = target.info;
    if target.update {
        let Version::DeleteMarker(found) = readable(&journal.versions[at])? else {
            return Err(unexpected());
        };
        let mut changed = found.clone();
        changed.system.get_or_insert_default();
        for (key, value) in delete_state_entries(info) {
            put_text(&mut changed.system, &key, value);
        }
        target::replace(format, journal, at, Version::DeleteMarker(changed))?;
        return Ok(String::new());
    }
    // a marker that cannot be read is removed all the same
    journal.versions.remove(at);
    if info.mark_deleted && purge_not_complete(info) {
        target::insert(format, journal, target.marker.clone())?;
    } else if info.deleted && target.id == VersionId::default() {
        target::insert(format, journal, target.marker.clone())?;
    }
    Ok(String::new())
}

/// Records the state of the purge on the object at `at`; the server answers with the data directory of the object, which
/// stays where it is.
fn purge_status(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    at: usize,
    target: &Target<'_>,
) -> anyhow::Result<String> {
    let Version::Object(found) = readable(&journal.versions[at])? else {
        return Err(unexpected());
    };
    let mut changed = found.clone();
    let state = &target.info.replication_state;
    put_text(&mut changed.system, VERSION_PURGE_STATUS_KEY, state.version_purge_status_internal.clone().into_bytes());
    for (key, value) in &state.reset_statuses_map {
        put_text(&mut changed.system, key, wire_string_to_bytes(value).into_owned());
    }
    let data_dir = uuid::Uuid::from_bytes(changed.data_dir.0).to_string();
    target::replace(format, journal, at, Version::Object(changed))?;
    Ok(data_dir)
}

/// Deletes, or changes, the first version that has the id and a kind the delete applies to; the data directory it leaves,
/// none when no such version is there.
pub(super) fn delete_matching(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    target: &Target<'_>,
) -> anyhow::Result<Option<String>> {
    for at in 0..journal.versions.len() {
        let (id, kind) = (journal.versions[at].listed.id, journal.versions[at].listed.kind);
        if id != target.id {
            continue;
        }
        match kind {
            VersionKind::Legacy => return legacy(format, journal, at, target).map(Some),
            VersionKind::DeleteMarker => return marker(format, journal, at, target).map(Some),
            VersionKind::Object if target.update && !target.info.deleted => {
                return purge_status(format, journal, at, target).map(Some);
            }
            VersionKind::Object => {}
        }
    }
    Ok(None)
}
