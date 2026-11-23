use crate::cmd::storage_datatypes::FileInfo;
use crate::reloc::ilm::is_restored_object_on_disk;
use crate::internal::bucket::lifecycle;
use crate::cmd::erasure_metadata_impls::tier_refuses_delete_all;

impl FileInfo {
// IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn is_remote(&self) -> bool {
        if self.transition_status != lifecycle::TRANSITION_COMPLETE {
            return false;
        }
        !is_restored_object_on_disk(&self.metadata)
    }
}

impl FileInfo {
// deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn delete_all_tier_refuses(&self) -> bool {
        tier_refuses_delete_all(self.tier_free_version(), &self.transition_status, &self.transition_tier, &self.transitioned_obj_name)
    }
}
