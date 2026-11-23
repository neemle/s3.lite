use crate::domain::kernel::bpool;
use s3lite_sysio::disk;

// Default r/w block size for normal objects.

// AlignedBytePool is a pool of fixed size aligned blocks
pub struct AlignedBytePool {
    pub size: usize,
    pub pool: bpool::Pool<Box<disk::AlignedBuf>>,
}

impl AlignedBytePool {
// Get a block.
    pub fn get_value(&self) -> Box<disk::AlignedBuf> {
        self.pool.get_value()
    }

// Put a block.
    pub fn put(&self, pb: Box<disk::AlignedBuf>) {
        if pb.len() == self.size {
            self.pool.put(pb);
        }
    }
}
