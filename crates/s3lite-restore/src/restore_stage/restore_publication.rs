use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::restore_stage::known_entry::KnownEntry;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::Revision;
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::{container_of, drive_format};

// restorePublication remembers, for a commit that published the staged copy
// on some drives but not on a write quorum, what each drive held before the
// commit (Sᵢ), what the commit wrote there (Pᵢ) and what a convergence writes
// there (Vᵢ), in the order of the version's erasure distribution. Only the
// worker that published knows them; a convergence touches a version only
// while every drive holds one of them.
#[derive(Clone, Default)]
pub struct RestorePublication {
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub uv: [u8; 16],
    pub data_dir: String,
    pub attempt: Option<RestoreAttempt>,
    pub quorum: usize,
    pub dist: Vec<usize>,
    pub before: Vec<Option<Revision>>,
    pub any_before: HashSet<Revision>,
    pub published: HashSet<Revision>,
    pub conv: Vec<FileInfo>,
    pub conv_keys: HashSet<Revision>,
}

impl RestorePublication {
/// Sorts an entry of the drive in `slot` into what this publication knows; any other entry stops it.
    pub fn known_entry(&self, key: &Revision, slot: usize) -> Result<KnownEntry> {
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
    fn drive_revision(&self, raw: &RawFileInfo, error: &Option<Error>) -> Option<Revision> {
        let format = drive_format(XlMetaSettings::default());
        // The steps chain: a drive that fails any of them has no revision, without an arm of its own.
        error.is_none().then_some(())
            .and_then(|()| container_of(raw.buf.as_deref().unwrap_or(&[])).ok())
            .and_then(|record| Some((format.decode(&record).ok()?.versions, format.revisions(&record).ok()?)))
            .and_then(|(versions, revisions)| versions.iter().zip(revisions).find(|(version, _)| (version.listed.id.0 == self.uv) & !version.flags.free_version).map(|(_, revision)| revision))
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

#[cfg(test)]
mod revision_unit_tests;
