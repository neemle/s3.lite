
// ---------------------------------------------------------------------------
// The CRC flavours as incremental hashers (the reference hash/crc32 and hash/crc64; no counterpart in the
// sha2 family).
// ---------------------------------------------------------------------------
#[derive(Clone, Copy)]
pub(crate) enum CrcKind {
    Ieee,
    Castagnoli,
    Nvme,
}

impl CrcKind {
// The size of the checksum in bytes.
    pub(super) fn size(self) -> usize {
        match self {
            CrcKind::Ieee | CrcKind::Castagnoli => 4,
            CrcKind::Nvme => 8,
        }
    }
}

#[cfg(test)]
#[path = "crc_kind_tests.rs"]
mod crc_kind_tests;
