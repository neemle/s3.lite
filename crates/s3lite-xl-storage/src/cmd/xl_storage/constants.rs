use crate::internal::ioutil as xioutil;
use std::sync::LazyLock;
use crate::domain::kernel::units;
use crate::internal::disk;

// For hardrives it is possible to set this to a lower value to avoid any
// spike in latency. But currently we are simply keeping it optimal for SSDs.

// bigFileThreshold is the point where we add readahead to put operations.
pub const BIG_FILE_THRESHOLD: i64 = 128 * units::MIB;

// XL metadata file backup file carries previous per object metadata.
pub(crate) const XL_STORAGE_FORMAT_FILE_BACKUP: &str = "xl.meta.bkp";

pub(crate) const ALMOST_FILLED_PERCENT: f64 = 0.05;

pub static ALIGNED_BUF: LazyLock<disk::AlignedBuf> = LazyLock::new(|| {
    // func init()
    let mut block = disk::aligned_block(xioutil::DIRECTIO_ALIGN_SIZE as usize);
    use rand::Rng;
    rand::rng().fill_bytes(&mut block);
    block
});
