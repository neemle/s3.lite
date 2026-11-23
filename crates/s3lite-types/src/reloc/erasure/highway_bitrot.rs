use digest::DynDigest;
use crate::reloc::erasure::MAGIC_HIGHWAY_HASH256_KEY;

/// HighwayHash-256 keyed with `magicHighwayHash256Key`; the sum is the four little endian u64 words
/// (the on-disk bitrot contract, pinned by `bitrotSelfTest`).
#[derive(Clone)]
pub(crate) struct HighwayBitrot {
    pub(super) hasher: highway::HighwayHasher,
}

impl HighwayBitrot {
pub fn new() -> Self {
        let mut words = [0u64; 4];
        for (w, chunk) in words.iter_mut().zip(MAGIC_HIGHWAY_HASH256_KEY.chunks_exact(8)) {
            *w = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        HighwayBitrot { hasher: highway::HighwayHasher::new(highway::Key(words)) }
    }
}

impl DynDigest for HighwayBitrot {
    fn update(&mut self, data: &[u8]) {
        highway::HighwayHash::append(&mut self.hasher, data);
    }
    fn finalize_into(self, buffer: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        let mut me = self;
        me.finalize_into_reset(buffer)
    }
    fn finalize_into_reset(&mut self, out: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        if out.len() != 32 {
            return Err(digest::InvalidBufferSize);
        }
        for (chunk, w) in out.chunks_exact_mut(8).zip(highway::HighwayHash::finalize256(self.hasher.clone())) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
        *self = HighwayBitrot::new();
        Ok(())
    }
    fn reset(&mut self) {
        *self = HighwayBitrot::new();
    }
    fn output_size(&self) -> usize {
        32
    }
    fn box_clone(&self) -> Box<dyn DynDigest> {
        Box::new(self.clone())
    }
}
