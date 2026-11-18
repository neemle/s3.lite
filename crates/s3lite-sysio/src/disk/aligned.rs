//! [`AlignedBuf`]: the block the O_DIRECT paths read and write through.

/// The O_DIRECT block size: the start address and the length of a direct I/O buffer are multiples of it.
const ALIGNMENT: usize = 4096;

/// One aligned unit of the allocation; a `Vec` of these carries the alignment a `Vec<u8>` cannot.
#[derive(Clone)]
#[repr(C, align(4096))]
struct Block([u8; ALIGNMENT]);

/// A zeroed heap block of a fixed length whose start address is aligned to 4096 bytes; it derefs to the byte slice. The
/// empty block is the `Default`.
#[derive(Default)]
pub struct AlignedBuf {
    blocks: Vec<Block>,
    len: usize,
}

impl AlignedBuf {
    /// A zeroed block of `len` bytes.
    pub fn new(len: usize) -> AlignedBuf {
        AlignedBuf { blocks: vec![Block([0; ALIGNMENT]); len.div_ceil(ALIGNMENT)], len }
    }
}

impl std::ops::Deref for AlignedBuf {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: `blocks` holds `len.div_ceil(ALIGNMENT)` initialised blocks of `ALIGNMENT` bytes each, so `len` bytes are readable.
        unsafe { std::slice::from_raw_parts(self.blocks.as_ptr().cast::<u8>(), self.len) }
    }
}

impl std::ops::DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `deref`; `&mut self` makes the access unique.
        unsafe { std::slice::from_raw_parts_mut(self.blocks.as_mut_ptr().cast::<u8>(), self.len) }
    }
}

#[cfg(test)]
mod tests;
