use serde::{Deserialize, Serialize};
use crate::cmd::xl_storage_format_v2::constants::{INVALID_ERASURE_ALGO, LAST_ERASURE_ALGO};

/// ErasureAlgo defines common type of different erasure algorithms
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ErasureAlgo(pub u8);

impl ErasureAlgo {
pub fn valid(&self) -> bool {
        let erasure_algo = *self;
        erasure_algo > INVALID_ERASURE_ALGO && erasure_algo < LAST_ERASURE_ALGO
    }
}
