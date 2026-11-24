use crate::prelude::*;
use crate::*;
use crate::restore_stage::restore_owner::{file_info_revision, restore_published, restore_unrestored};
use crate::restore_stage::restore_publication::RestorePublication;
use crate::restore_stage::restore_commit::RestoreCommit;

/// What a commit writes where: the publication it may have to converge, the drive and the entry of every slot.
pub struct PublishPlan {
    pub(super) publication: RestorePublication,
    pub(super) targets: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) files: Vec<FileInfo>,
}

impl PublishPlan {
/// Plans the drive at `drive_index`, which holds the shard of `slot`.
    pub(super) fn plan_drive(&mut self, commit: &RestoreCommit<'_>, generation: &RestoreGeneration, drive_index: usize, slot: usize) {
        if let Some(revision) = &generation.revs[drive_index] {
            self.publication.before[slot] = Some(revision.clone());
            self.publication.any_before.insert(revision.clone());
        }
        let unrestored = restore_unrestored(&generation.fi, slot);
        // An entry that has no revision is an entry that cannot be written (the write refuses it with its own error), so it
        // has no key to be recognized by and the plan goes on. The unrestored entry has no restore header: its flag never
        // varies.
        self.publication.conv_keys.extend(file_info_revision(&unrestored).ok());
        self.publication.conv[slot] = unrestored;
        if generation.disks[drive_index].is_none() || !commit.state.staged[slot] {
            return;
        }
        let file_info = restore_published(&generation.drives[drive_index], &generation.fi, commit.state, slot);
        self.publication.published.extend(file_info_revision(&file_info).ok());
        self.targets[slot] = generation.disks[drive_index].clone();
        self.files[slot] = file_info;
    }
}
