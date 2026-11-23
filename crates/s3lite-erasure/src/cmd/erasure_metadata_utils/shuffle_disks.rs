use s3lite_ports::ports::storage::StorageAPI;
use crate::prelude::Error;
use std::sync::Arc;
use crate::cmd::erasure_metadata_utils::shuffle_with_dist;

// shuffleDisks - shuffle input disks slice depending on the
// erasure distribution. Return shuffled slice of disks with
// their expected distribution.
pub fn shuffle_disks(disks: &[Option<Arc<dyn StorageAPI>>], distribution: &[usize]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    shuffle_with_dist::<Option<Arc<dyn StorageAPI>>>(disks, distribution)
}

// evalDisks - returns a new slice of disks where nil is set if
// the corresponding error in errs slice is not nil
pub fn eval_disks(disks: &[Option<Arc<dyn StorageAPI>>], errs: &[Option<Error>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    disks.iter().zip(errs).map(|(disk, error)| disk.clone().filter(|_| error.is_none())).collect()
}
