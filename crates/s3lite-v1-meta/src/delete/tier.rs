//! The deletes that concern content held by a tier: the free version that tracks it, the copy of it restored to the
//! drive, and the object that moves to the tier or goes with it.
use anyhow::anyhow;
use s3lite_http::internal::http as headers;
use s3lite_stored_model::{Journal, MetadataError, ObjectVersion, Version, VersionId, VersionKind};
use s3lite_types::cmd::{
    FileInfo, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, StorageError,
};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

use super::shared::left_behind;
use super::target::{self, Target, readable};
use crate::format::V1MetadataFormat;
use crate::rules::free;
use crate::write::entries::{put_text, swap_remove};
use crate::write::failure;

const COMPLETE: &str = "complete";

fn text(format: &V1MetadataFormat, system: &[(Vec<u8>, Vec<u8>)], name: &str) -> String {
    let found = format.naming.position(system, name);
    found.map(|at| String::from_utf8_lossy(&system[at].1).into_owned()).unwrap_or_default()
}

/// A free version to delete has to be the free version of the tiered content that `info` describes.
pub(super) fn check_free_version(
    format: &V1MetadataFormat,
    journal: &Journal,
    id: VersionId,
    info: &FileInfo,
) -> anyhow::Result<()> {
    let Some(entry) = journal.versions.iter().find(|entry| entry.listed.id == id) else {
        return Err(StorageError::FileVersionNotFound.into());
    };
    let Version::DeleteMarker(marker) = readable(entry)? else {
        return Err(StorageError::FileVersionNotFound.into());
    };
    let system = marker.system.as_deref().unwrap_or_default();
    let tracked = format.naming.position(system, "free-version").is_some()
        && text(format, system, "transition-tier") == info.transition_tier
        && text(format, system, "transitioned-object") == info.transitioned_obj_name
        && text(format, system, "transitioned-versionID") == info.transition_version_id;
    if tracked {
        Ok(())
    } else {
        Err(StorageError::FileVersionNotFound.into())
    }
}

/// Removes the restored copy of a tiered object from its record; the data directory to delete, if any.
pub(super) fn expire_restored(format: &V1MetadataFormat, journal: &mut Journal, id: VersionId) -> anyhow::Result<String> {
    let Some(at) = journal.versions.iter().position(|entry| entry.listed.id == id) else {
        return Err(StorageError::FileVersionNotFound.into());
    };
    // only a completed tiered object owns a cache
    let Version::Object(found) = readable(&journal.versions[at])? else {
        return Ok(String::new());
    };
    if text(format, found.system.as_deref().unwrap_or_default(), "transition-status") != COMPLETE {
        return Ok(String::new());
    }
    let mut changed = found.clone();
    for name in [headers::AMZ_RESTORE, headers::AMZ_RESTORE_EXPIRY_DAYS, headers::AMZ_RESTORE_REQUEST_DATE] {
        let held = changed.user.iter().flatten().position(|(key, _)| key.as_slice() == name.as_bytes());
        if let Some(position) = held {
            swap_remove(&mut changed.user, position);
        }
    }
    let (object_id, data_dir) = (changed.id, changed.data_dir);
    target::replace(format, journal, at, Version::Object(changed))?;
    Ok(left_behind(journal, object_id, data_dir))
}

/// Marks the object as moved to its tier: where its content is kept, and no data of its own.
fn set_transition(format: &V1MetadataFormat, object: &mut ObjectVersion, info: &FileInfo) {
    let kept = [
        (META_TIER_STATUS.as_str(), &info.transition_status),
        (META_TIER_OBJ_NAME.as_str(), &info.transitioned_obj_name),
        (META_TIER_VERSION_ID.as_str(), &info.transition_version_id),
        (META_TIER_NAME.as_str(), &info.transition_tier),
    ];
    for (key, value) in kept {
        put_text(&mut object.system, key, value.clone().into_bytes());
    }
    let exact = format!("{RESERVED_METADATA_PREFIX_LOWER}inline-data");
    let held = object.system.iter().flatten().position(|(key, _)| key.as_slice() == exact.as_bytes());
    if let Some(position) = held {
        swap_remove(&mut object.system, position);
    }
    let alias = format.naming.position(object.system.as_deref().unwrap_or_default(), "inline-data");
    if let Some(position) = alias {
        swap_remove(&mut object.system, position);
    }
}

/// The free version that tracks the tiered content of a removed object, when it has any to track.
fn track_content(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    object: &ObjectVersion,
    info: &FileInfo,
) -> anyhow::Result<()> {
    let removed = Version::Object(Box::new(object.clone()));
    if info.skip_tier_free_version() || !free::transitioned(&format.naming, &removed) {
        return Ok(());
    }
    let free_id = uuid::Uuid::parse_str(&info.tier_free_version_id())?;
    let marker = free::marker_for(&format.naming, &removed, VersionId(*free_id.as_bytes()));
    // a version of no time is no version to add, whatever the one it tracks was
    if marker.modified_ns() <= 0 {
        return Err(anyhow!("attempted to add invalid version"));
    }
    let entry = format.sealer().rewrite(marker, format.writer_stamp).map_err(failure)?;
    target::insert_entry(format, journal, entry)
}

/// Removes the object at `at`, or moves it to its tier; the data directory it leaves.
fn remove_or_transition(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    at: usize,
    target: &Target<'_>,
) -> anyhow::Result<String> {
    let info = target.info;
    let Version::Object(found) = readable(&journal.versions[at])? else {
        return Err(failure(MetadataError::Corrupt("header")));
    };
    let object = found.clone();
    let mut pending = Ok(());
    if info.transition_status == COMPLETE {
        let mut moved = object.clone();
        set_transition(format, &mut moved, info);
        target::replace(format, journal, at, Version::Object(moved))?;
    } else {
        journal.versions.remove(at);
        pending = track_content(format, journal, &object, info);
    }
    if info.deleted {
        pending = target::insert(format, journal, target.marker.clone());
    }
    let data_dir = left_behind(journal, object.id, object.data_dir);
    // data another version keeps is not left behind, and a failure to track the content is not told then
    if data_dir.is_empty() {
        return Ok(data_dir);
    }
    pending?;
    Ok(data_dir)
}

/// Removes the first object that has the id, or moves it to its tier; the data directory it leaves, none when no object
/// has the id.
pub(super) fn delete_object(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    target: &Target<'_>,
) -> anyhow::Result<Option<String>> {
    let found = journal
        .versions
        .iter()
        .position(|entry| entry.listed.kind == VersionKind::Object && entry.listed.id == target.id);
    found.map(|at| remove_or_transition(format, journal, at, target)).transpose()
}
