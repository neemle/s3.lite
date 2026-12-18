//! The deletes that concern content held by a tier: the free version that tracks it, the copy of it restored to the
//! drive, and the object that moves to the tier or goes with it.
use s3lite_http::internal::http as headers;
use s3lite_stored_model::{Journal, ObjectVersion, Version, VersionId, VersionKind};
use s3lite_types::cmd::{
    FileInfo, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, StorageError,
};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

use super::shared::left_behind;
use super::target::{self, Target, object_at, readable};
use crate::format::V1MetadataFormat;
use crate::rules::{free, order};
use crate::write::entries::{put_text, swap_remove, swap_remove_by};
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
pub(super) fn expire_restored(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    info: &FileInfo,
    id: VersionId,
) -> anyhow::Result<String> {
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
        swap_remove(&mut changed.user, name.as_bytes());
    }
    let (object_id, data_dir) = (changed.id, changed.data_dir);
    target::replace_object(format, journal, at, changed);
    // the restored copy was kept inline under the id of the object, whoever else keeps the data directory
    super::drop_inline_data(journal, info, "");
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
    // the entry spelled as it is read, then the first that names the same thing in another spelling
    let exact = format!("{RESERVED_METADATA_PREFIX_LOWER}inline-data");
    swap_remove(&mut object.system, exact.as_bytes());
    swap_remove_by(&mut object.system, |held| format.naming.position(held, "inline-data"));
}

/// The version to track is of no time, and no version of no time is added to a record.
#[derive(Debug)]
struct NoTime;

impl std::fmt::Display for NoTime {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("attempted to add invalid version")
    }
}

impl std::error::Error for NoTime {}

/// How much room the free version of tiered content has: the record may hold `max_versions` versions at most, and the
/// free version does not take the id `reserved` either.
pub(super) struct Room {
    pub(super) max_versions: usize,
    pub(super) reserved: Option<VersionId>,
}

/// The free version that tracks the tiered content of a removed object, when it has any to track. The record may hold
/// `max_versions` versions at most: a delete takes a version out first, so it asks for no more room than the record has
/// and passes no limit; a write that replaces a version in place needs a place of its own for it. `reserved` is the id of
/// the marker a delete is to leave: the free version does not take it either.
pub(super) fn track_content(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    object: &ObjectVersion,
    info: &FileInfo,
    room: Room,
) -> anyhow::Result<()> {
    let removed = Version::Object(Box::new(object.clone()));
    if info.skip_tier_free_version() || !free::transitioned(&format.naming, &removed) {
        return Ok(());
    }
    let free_id = uuid::Uuid::parse_str(&info.tier_free_version_id())?;
    // the nil id is the id of a version that is no free version: it would sort in front of the object with the same id
    if free_id.is_nil() {
        return Err(anyhow::anyhow!("Invalid Tier Object delete marker versionId {free_id}"));
    }
    // A version of no time is no version to add. Only where the id says what the server does (it swallows that when another
    // version keeps the directory) is it told apart from an id that cannot be used, which the server stops at.
    if removed.modified_ns() <= 0 {
        return Err(NoTime.into());
    }
    // an id a version has is no id for another: a lookup of it would find the first and hide the other. Only a free version
    // that is to be inserted needs an id of its own, so this is asked where it is.
    let taken = VersionId(*free_id.as_bytes());
    if room.reserved == Some(taken) || journal.versions.iter().any(|entry| entry.listed.id == taken) {
        return Err(anyhow::anyhow!("Invalid Tier Object delete marker versionId {free_id}: a version has it"));
    }
    let marker = free::marker_for(&format.naming, &removed, VersionId(*free_id.as_bytes()));
    let entry = format.sealer().changed_marker(marker, format.writer_stamp);
    order::insert_new(journal, entry, room.max_versions).map_err(failure)
}

/// Removes the object at `at`, or moves it to its tier; the data directory it leaves.
fn remove_or_transition(
    format: &V1MetadataFormat,
    journal: &mut Journal,
    at: usize,
    target: &Target<'_>,
) -> anyhow::Result<String> {
    let info = target.info;
    let object = object_at(journal, at)?;
    let mut pending = Ok(());
    if info.transition_status == COMPLETE {
        let mut moved = object.clone();
        set_transition(format, &mut moved, info);
        target::replace_object(format, journal, at, Box::new(moved));
        // what it kept inline under its own id is bytes of a version that has no data of its own now, whoever else keeps
        // the data directory
        super::drop_inline_data(journal, info, "");
    } else {
        journal.versions.remove(at);
        // a version of no time cannot be tracked at all, and where another version keeps the directory that is no reason to
        // refuse the delete
        let shared = left_behind(journal, object.id, object.data_dir).is_empty();
        let room = Room { max_versions: usize::MAX, reserved: info.deleted.then_some(target.id) };
        pending = track_content(format, journal, &object, info, room)
            .or_else(|error| if error.is::<NoTime>() && shared { Ok(()) } else { Err(error) });
    }
    // the first thing that went wrong is what is told: the marker of a delete does not make up for a content that nothing
    // tracks, and a directory another version keeps does not either
    if info.deleted && pending.is_ok() {
        // the object that stays, moved to its tier, keeps its id: a marker with it would be hidden behind it
        let held = journal.versions.iter().any(|entry| entry.listed.id == target.id);
        pending = if held && target.marker.is_some() {
            Err(anyhow::anyhow!("the marker of a delete cannot take the id of a version that stays: {}", target.info.version_id))
        } else {
            target::insert(format, journal, target.marker.clone())
        };
    }
    pending.map(|()| left_behind(journal, object.id, object.data_dir))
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
