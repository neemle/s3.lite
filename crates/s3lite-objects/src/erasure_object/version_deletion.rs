use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;

// One version delete or delete marker creation, applied to the drives of the set.
#[derive(Clone)]
pub(super) struct VersionDeletion {
    pub(super) bucket: String,
    pub(super) object: String,
    pub(super) file_info: FileInfo,
    pub(super) force_del_marker: bool,
    pub(super) purge: bool,
}

impl VersionDeletion {
pub(super) async fn apply(self, disk: Option<Arc<dyn StorageAPI>>) -> Result<()> {
        let Some(disk) = disk else {
            return Err(anyhow::Error::new(StorageError::DiskNotFound));
        };
        let options = DeleteVersionOpts { force_del_marker: self.force_del_marker, opts: DeleteOptions::default() };
        let result = disk.delete_version(&GLOBAL_CONTEXT, StoragePath::new(self.bucket, self.object), self.file_info, options).await;
        // Physical removal and reliable already-absent replies are the same
        // outcome. Creation and metadata updates must not use this quorum.
        match result {
            Err(error) if self.purge && Self::is_already_absent(&error) => Ok(()),
            other => other,
        }
    }

fn is_already_absent(error: &Error) -> bool {
        let message = error.to_string();
        message == StorageError::FileNotFound.to_string() || message == StorageError::FileVersionNotFound.to_string()
    }
}
