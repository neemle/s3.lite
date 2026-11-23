use crate::cmd::CachedFolder;
use s3lite_types::reloc::usage_cache::DataUsageHashMap;

/// What the listing of a folder found: the subfolders (known and new), whether it holds objects, and the children of
/// the previous cycle that the listing did not see (the candidates of the heal check).
#[derive(Default)]
pub(super) struct FolderListing {
    pub(super) existing: Vec<CachedFolder>,
    pub(super) new: Vec<CachedFolder>,
    pub(super) found_objects: bool,
    pub(super) abandoned: DataUsageHashMap,
}

impl FolderListing {
pub(super) fn total_folders(&self) -> usize {
        self.existing.len() + self.new.len()
    }
}
