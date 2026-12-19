//! A rename of the data of an object into place: the record of the destination gets the version that arrives, and the data
//! of the version it replaces is dropped from the record when no other version holds it.
use s3lite_ports::ports::metadata::Renamed;
use s3lite_stored_model::{DataDirId, Journal, Version, VersionId, VersionKind};
use s3lite_types::cmd::FileInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

use super::target::{object_at, readable};
use super::{drop_inline_data, shared, tier};
use crate::format::V1MetadataFormat;
use crate::rules::{inline, validity};
use crate::wire::{container, entry};
use crate::write::{self, failure, identifier};

/// Adds the free version that tracks the tiered content of the null version a write replaces.
fn track_replaced(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo) -> anyhow::Result<()> {
    let found = journal
        .versions
        .iter()
        .position(|entry| entry.listed.id == VersionId::default() && entry.listed.kind == VersionKind::Object);
    let Some(at) = found else {
        return Ok(());
    };
    let Ok(object) = object_at(journal, at) else {
        return Ok(());
    };
    tier::track_content(format, journal, &object, info, tier::Room { max_versions: format.max_versions, reserved: None })
}

/// The data directory of the version the write replaces, when it has one that no other version holds.
fn replaced_data(journal: &Journal, info: &FileInfo) -> Option<String> {
    let requested = if info.version_id.is_empty() { NULL_VERSION_ID } else { info.version_id.as_str() };
    let id = VersionId(identifier(requested).ok()?);
    let entry = journal.versions.iter().find(|entry| entry.listed.id == id)?;
    // a version that cannot be read has no data directory to name
    let data_dir = match readable(entry).ok()? {
        // an object the server takes for invalid (no algorithm set, no shards) names no directory
        Version::Object(object) if validity::complete(object) => uuid::Uuid::from_bytes(object.data_dir.0).to_string(),
        Version::Legacy(legacy) => String::from_utf8_lossy(&legacy.object.data_dir).into_owned(),
        _ => String::new(),
    };
    let held = match uuid::Uuid::parse_str(&data_dir) {
        Ok(named) => shared::count(journal, id, DataDirId(*named.as_bytes())),
        Err(_) => 0,
    };
    (!data_dir.is_empty() && held == 0).then_some(data_dir)
}

/// Refuses a write that would put other bytes under a key another version can reach by any lookup (`inline::reached`): the
/// key of the id the write is for as the readers spell it, and as the writer spells it (the caller's text, which is another
/// key for the id of all zeros). The version that reads the key would read the bytes of the write, or, where the write keeps
/// its data on the disk, a shard ahead of them; the key may hold a shard or none, a version that names it as its data
/// directory reads there when it has no shard of its own. Nothing is lost then, and nothing is aliased. A write of the same
/// bytes changes nothing for the versions that read the shard, and is the one the server allows. Healing is no exception.
fn protect_readers(journal: &Journal, info: &FileInfo) -> anyhow::Result<()> {
    let requested = if info.version_id.is_empty() { NULL_VERSION_ID } else { info.version_id.as_str() };
    let own = identifier(requested).ok().map(VersionId);
    let spelled = requested.as_bytes().to_vec();
    let canonical = own.map_or_else(|| spelled.clone(), inline::id_key);
    let incoming = if info.deleted || !write::carries_data(info) { None } else { info.data.as_deref() };
    let incoming = incoming.filter(|bytes| !bytes.is_empty());
    for key in [canonical, spelled] {
        let held = inline::kept(journal, &key);
        if (held.is_some() || incoming.is_some()) && incoming != held && inline::reached(journal, &key, own) {
            return Err(anyhow::anyhow!(
                "the shard of version {requested} is read by another version, and the write does not keep its bytes"
            ));
        }
    }
    Ok(())
}

pub(crate) fn with_renamed_version(
    format: &V1MetadataFormat,
    record: &[u8],
    info: &FileInfo,
    healing: bool,
) -> anyhow::Result<Renamed> {
    let mut journal = if record.is_empty() {
        Journal::default()
    } else {
        container::decode(&format.sealer(), record).map_err(failure)?
    };
    entry::admitted(&format.naming, &mut journal.versions);
    // Empty id, or the id of the null version: the null version is replaced, and what its tier holds is to be deleted
    // later. Restoring and healing replace nothing. A free version that cannot be added is told, or the content of the
    // tier would be left with nothing that tracks it.
    let null = info.version_id.is_empty() || info.version_id == NULL_VERSION_ID;
    if null && !info.is_restore_obj_req() && !info.healing() {
        track_replaced(format, &mut journal, info)?;
    }
    // when healing, the old directory is the new one: there is nothing to purge
    let old_data_dir = replaced_data(&journal, info).filter(|_| !healing).unwrap_or_default();
    protect_readers(&journal, info)?;
    if !healing {
        // The data the replaced version had inline goes whether or not another version keeps its data in the same
        // directory: only the directory is protected then, and a stale shard under the id would be read ahead of the new
        // data.
        drop_inline_data(&mut journal, info, &old_data_dir);
    }
    write::add(format, &mut journal, info)?;
    let versions = journal.versions.len();
    Ok(Renamed { record: container::encode(&format.naming, &journal), old_data_dir, versions })
}
