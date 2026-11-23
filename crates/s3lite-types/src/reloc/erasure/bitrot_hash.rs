use crate::prelude::Result;
use digest::DynDigest;

/// BitrotHash is the streaming checksum of one bitrot algorithm. `Sum` leaves the running state untouched; the
/// block size is only needed by the bitrot self test.
pub struct BitrotHash {
    pub(super) digest: Box<dyn DynDigest + Send>,
    pub(super) block_size: usize,
}

impl BitrotHash {
pub(super) fn new(digest: Box<dyn DynDigest + Send>, block_size: usize) -> Self {
        BitrotHash { digest, block_size }
    }

/// Write adds more data to the running hash. It never fails.
    pub fn write_from(&mut self, buffer: &[u8]) -> Result<usize> {
        self.digest.update(buffer);
        Ok(buffer.len())
    }

/// Sum appends the current hash to b and returns the resulting slice.
    pub fn sum(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out.extend_from_slice(&self.digest.box_clone().finalize());
        out
    }

pub fn reset(&mut self) {
        self.digest.reset();
    }

pub fn size(&self) -> usize {
        self.digest.output_size()
    }

pub fn block_size(&self) -> usize {
        self.block_size
    }
}

// The hash absorbs everything written to it (`std::io::copy(&mut src, &mut hash)`).
impl std::io::Write for BitrotHash {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        BitrotHash::write_from(self, buffer).map_err(std::io::Error::other)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
