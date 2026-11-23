use serde::{Deserialize, Serialize};
use crate::cmd::xl_storage_format_v2::constants::{INVALID_CHECKSUM_ALGO, LAST_CHECKSUM_ALGO};

/// ChecksumAlgo defines common type of different checksum algorithms
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChecksumAlgo(pub u8);

impl ChecksumAlgo {
pub fn valid(&self) -> bool {
        let checksum_algo = *self;
        checksum_algo > INVALID_CHECKSUM_ALGO && checksum_algo < LAST_CHECKSUM_ALGO
    }
}
