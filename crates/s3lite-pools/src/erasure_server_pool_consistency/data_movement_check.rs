use crate::prelude::*;
use crate::*;

// DataMovementCheck decides whether a version may still be moved out of its source pool.
pub(super) struct DataMovementCheck<'a> {
    pub(super) object: ObjectRef<'a>,
    pub(super) version_id: &'a str,
    pub(super) options: &'a ObjectOptions,
}

impl DataMovementCheck<'_> {
fn is_source(&self, copy: &PoolObjInfo) -> bool {
        copy.index as i64 == self.options.src_pool_idx as i64
    }

fn superseded(&self) -> Error {
        Error::new(DataMovementOverwriteErr {
            bucket: self.object.bucket.to_string(),
            object: self.object.object.to_string(),
            version_id: self.options.version_id.clone(),
            err: Some(anyhow::Error::new(DataMovementError::DataMovementSuperseded).into()),
            ..Default::default()
        })
    }

pub(super) fn verify(&self, copies: &[PoolObjInfo]) -> Result<()> {
        // The snapshot may have been purged or replaced after the reader opened.
        // In that case the walker must leave the current source state alone.
        let source_present = copies.iter().any(|copy| self.is_source(copy) && copy.obj_info.mod_time == self.options.m_time && copy.obj_info.delete_marker == self.options.delete_marker);
        if !source_present {
            return Err(Error::new(VersionNotFound { bucket: self.object.bucket.to_string(), object: decode_dir_object(self.object.object), version_id: self.version_id.to_string(), ..Default::default() }));
        }
        if copies.iter().any(|copy| !self.is_source(copy) && copy.obj_info.mod_time > self.options.m_time) {
            return Err(self.superseded());
        }
        // The copies are ordered newest first and the source holds the version at the time of the move, so a winner that is
        // not the source is no older than it, and no newer than it by the check above: it was written at that very time.
        let winner = &copies[0];
        if !self.is_source(winner) && copies.iter().any(|copy| self.is_source(copy) && Self::differs(copy, winner)) {
            return Err(self.superseded());
        }
        Ok(())
    }

fn differs(copy: &PoolObjInfo, winner: &PoolObjInfo) -> bool {
        copy.obj_info.e_tag != winner.obj_info.e_tag || copy.obj_info.delete_marker != winner.obj_info.delete_marker || copy.obj_info.size != winner.obj_info.size
    }
}
