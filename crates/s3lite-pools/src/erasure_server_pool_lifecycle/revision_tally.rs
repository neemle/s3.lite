use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_stored_model::{Revision as StoredRevision, VersionEntry};
use crate::erasure_server_pool_lifecycle::version_lock::{accepted_version, context_error};
use crate::erasure_server_pool_lifecycle::drive_metas::DriveMetas;
use crate::erasure_server_pool_lifecycle::revision::HeldRevision;

// RevisionTally counts the drives that hold each revision of each version; a drive counts once for each version.
#[derive(Default)]
pub(super) struct RevisionTally {
    // The revision of every version of every drive, in the order of DriveMetas.metas; none for a version that a drive
    // lists again under an id it listed before.
    pub(super) keys: Vec<Vec<Option<StoredRevision>>>,
    pub(super) revisions: HashMap<[u8; 16], HashMap<StoredRevision, HeldRevision>>,
    // The versions that are not free versions.
    pub(super) live: HashSet<[u8; 16]>,
}

impl RevisionTally {
pub(super) fn count(ctx: &Ctx, drives: &DriveMetas) -> Result<RevisionTally> {
        let mut tally = RevisionTally::default();
        for (versions, revisions) in drives.metas.iter().zip(&drives.revisions) {
            tally.count_drive(ctx, versions, revisions)?;
        }
        Ok(tally)
    }

fn count_drive(&mut self, ctx: &Ctx, versions: &[VersionEntry], revisions: &[StoredRevision]) -> Result<()> {
        let mut drive_keys: Vec<Option<StoredRevision>> = vec![None; versions.len()];
        let mut seen: HashSet<[u8; 16]> = HashSet::with_capacity(versions.len());
        for (position, (ver, key)) in versions.iter().zip(revisions).enumerate() {
            // Decoding and hashing every history has a cost; stop with the
            // request.
            if let Some(err) = context_error(ctx) {
                return Err(err);
            }
            let id = ver.listed.id.0;
            if !ver.flags.free_version {
                self.live.insert(id);
            }
            if !seen.insert(id) {
                continue;
            }
            drive_keys[position] = Some(*key);
            self.revisions.entry(id).or_default().entry(*key).or_insert_with(|| HeldRevision { entry: ver.clone(), count: 0 }).count += 1;
        }
        self.keys.push(drive_keys);
        Ok(())
    }

// The revision of each live version that more than half of the drives and its read quorum hold.
    pub(super) fn accept(&self, majority: usize, read_quorum: &dyn Fn(&VersionEntry) -> usize) -> Result<HashMap<[u8; 16], StoredRevision>> {
        let mut accepted: HashMap<[u8; 16], StoredRevision> = HashMap::with_capacity(self.live.len());
        for id in &self.live {
            // Only one revision can hold more than half of the drives.
            match self.most_held(id) {
                Some((key, held)) if held.count >= majority && held.count >= read_quorum(&held.entry) => {
                    accepted.insert(*id, *key);
                }
                _ => return Err(anyhow::Error::new(ErasureError::ReadQuorum)),
            }
        }
        Ok(accepted)
    }

fn most_held(&self, id: &[u8; 16]) -> Option<(&StoredRevision, &HeldRevision)> {
        self.revisions.get(id).into_iter().flatten().filter(|(key, _)| !key.is_free_version()).max_by_key(|(_, held)| held.count)
    }

// The strict merge orders the history. It has to hold exactly the
    // accepted revisions. A minority revision that sorts first would reset
    // its count, and one that shares the header could stand in for the
    // accepted one, so the merge only sees the accepted revision of each
    // version and free versions as they are. It sees the headers of the
    // keys, which do not differ between the drives of a revision.
    pub(super) fn accepted_versions(&self, drives: &DriveMetas, accepted: &HashMap<[u8; 16], StoredRevision>) -> Vec<Vec<VersionEntry>> {
        drives.metas.iter().zip(&self.keys).map(|(versions, keys)| {
            versions.iter().zip(keys).filter_map(|(ver, key)| accepted_version(ver, key, accepted)).collect()
        }).collect()
    }
}
