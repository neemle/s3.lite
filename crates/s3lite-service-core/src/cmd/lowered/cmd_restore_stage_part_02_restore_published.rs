//! Items lowered out of `cmd/restore_stage/part_02_restore_published` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use crate::cmd::KnownEntry::Before;
use crate::cmd::KnownEntry::Converged;
use anyhow::Error;
use crate::cmd::KnownEntry::Published;
use s3lite_types::cmd::RawFileInfo;
use s3lite_types::cmd::RestoreError;
use crate::cmd::RestorePublication;
use anyhow::Result;
use crate::cmd::RevisionKey;
use s3lite_types::cmd::XlMetaV2;
use crate::cmd::read_all_raw_file_info;
use crate::cmd::version_revision;
use s3lite_ctx::Ctx;

/// What a publication knows about an entry that a drive holds.
pub enum KnownEntry {
    Published,
    Converged,
    Before,
}

impl RestorePublication {
    /// Sorts an entry of the drive in `slot` into what this publication knows; any other entry stops it.
    pub fn known_entry(&self, key: &RevisionKey, slot: usize) -> Result<KnownEntry> {
        if self.published.contains(key) {
            return Ok(KnownEntry::Published);
        }
        if self.conv_keys.contains(key) {
            return Ok(KnownEntry::Converged);
        }
        // A drive that held no entry before the commit may hold one that the other drives held.
        let held_before = match self.before[slot].as_ref() {
            Some(before) => before == key,
            None => self.any_before.contains(key),
        };
        held_before.then_some(KnownEntry::Before).ok_or_else(|| anyhow::Error::new(RestoreError::RestoreSuperseded))
    }

    /// The revision of the entry that a drive holds of the version; none for a drive that cannot be read, holds no
    /// readable entry or does not hold the version.
    pub fn drive_revision(&self, raw: &RawFileInfo, error: &Option<Error>) -> Option<RevisionKey> {
        error.is_none().then_some(())?;
        let mut xl = XlMetaV2::default();
        xl.load_or_convert(raw.buf.as_deref().unwrap_or(&[])).ok()?;
        let version = xl.versions.iter().find(|version| (version.header.version_id == self.uv) & !version.header.free_version())?;
        Some(version_revision(version, xl.meta_v))
    }

    // classify reads the entry of the version on every drive and sorts it into
    // the slot of its drive: held tells which slots hold an entry this
    // publication knows, published and converged count the drives that hold
    // what the commit and the convergence write. A drive that cannot be read is
    // left out. An entry the publication does not know stops it.
    pub async fn classify(&self, _ctx: &Ctx, disks: &Vec<Option<Arc<dyn StorageAPI>>>) -> Result<(Vec<bool>, usize, usize)> {
        let (raws, errs) = read_all_raw_file_info(disks, &self.bucket, &self.object, false).await;
        let mut held = vec![false; disks.len()];
        let mut published = 0usize;
        let mut converged = 0usize;
        for (drive_index, (raw, error)) in raws.iter().zip(&errs).enumerate() {
            let Some(revision) = self.drive_revision(raw, error) else { continue };
            let slot = self.dist[drive_index] - 1;
            match self.known_entry(&revision, slot)? {
                KnownEntry::Published => published += 1,
                KnownEntry::Converged => converged += 1,
                KnownEntry::Before => {}
            }
            held[slot] = true;
        }
        Ok((held, published, converged))
    }
}
