use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_lifecycle::version_lock::{accepted_version, context_error};
use crate::erasure_server_pool_lifecycle::drive_metas::DriveMetas;
use crate::erasure_server_pool_lifecycle::revision::Revision;

// RevisionTally counts the drives that hold each revision of each version; a drive counts once for each version.
#[derive(Default)]
pub(super) struct RevisionTally {
    // The revision key of every version of every drive, in the order of DriveMetas.metas.
    pub(super) keys: Vec<Vec<RevisionKey>>,
    pub(super) revisions: HashMap<[u8; 16], HashMap<RevisionKey, Revision>>,
    // The versions that are not free versions.
    pub(super) live: HashSet<[u8; 16]>,
}

impl RevisionTally {
pub(super) fn count(ctx: &Ctx, drives: &DriveMetas) -> Result<RevisionTally> {
        let mut tally = RevisionTally::default();
        for (versions, &meta_v) in drives.metas.iter().zip(&drives.meta_versions) {
            tally.count_drive(ctx, versions, meta_v)?;
        }
        Ok(tally)
    }

fn count_drive(&mut self, ctx: &Ctx, versions: &[XlMetaV2ShallowVersion], meta_v: u8) -> Result<()> {
        let mut drive_keys = vec![RevisionKey::default(); versions.len()];
        let mut seen: HashSet<[u8; 16]> = HashSet::with_capacity(versions.len());
        for (position, ver) in versions.iter().enumerate() {
            // Decoding and hashing every history has a cost; stop with the
            // request.
            if let Some(err) = context_error(ctx) {
                return Err(err);
            }
            let id = ver.header.version_id;
            if !ver.header.free_version() {
                self.live.insert(id);
            }
            if !seen.insert(id) {
                continue;
            }
            let key = version_revision(ver, meta_v);
            drive_keys[position] = key.clone();
            self.revisions.entry(id).or_default().entry(key).or_insert_with(|| Revision { ver: ver.clone(), meta_v, count: 0 }).count += 1;
        }
        self.keys.push(drive_keys);
        Ok(())
    }

// The revision of each live version that more than half of the drives and its read quorum hold.
    pub(super) fn accept(&self, majority: usize, read_quorum: &dyn Fn(&XlMetaV2ShallowVersion, u8) -> usize) -> Result<HashMap<[u8; 16], RevisionKey>> {
        let mut accepted: HashMap<[u8; 16], RevisionKey> = HashMap::with_capacity(self.live.len());
        for id in &self.live {
            // Only one revision can hold more than half of the drives.
            match self.most_held(id) {
                Some((key, revision)) if revision.count >= majority && revision.count >= read_quorum(&revision.ver, revision.meta_v) => {
                    accepted.insert(*id, key.clone());
                }
                _ => return Err(anyhow::Error::new(ErasureError::ReadQuorum)),
            }
        }
        Ok(accepted)
    }

fn most_held(&self, id: &[u8; 16]) -> Option<(&RevisionKey, &Revision)> {
        self.revisions.get(id).into_iter().flatten().filter(|(key, _)| !key.header.free_version()).max_by_key(|(_, revision)| revision.count)
    }

// The strict merge orders the history. It has to hold exactly the
    // accepted revisions. A minority revision that sorts first would reset
    // its count, and one that shares the header could stand in for the
    // accepted one, so the merge only sees the accepted revision of each
    // version and free versions as they are. It sees the headers of the
    // keys, which do not differ between the drives of a revision.
    pub(super) fn accepted_versions(&self, drives: &DriveMetas, accepted: &HashMap<[u8; 16], RevisionKey>) -> Vec<Vec<XlMetaV2ShallowVersion>> {
        drives.metas.iter().zip(&self.keys).map(|(versions, keys)| {
            versions.iter().zip(keys).filter_map(|(ver, key)| accepted_version(ver, key, accepted)).collect()
        }).collect()
    }
}
