use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo};
use crate::reloc::erasure::DEFAULT_BITROT_ALGORITHM;

impl ErasureInfo {
// GetChecksumInfo - get checksum of a part.
    pub fn get_checksum_info(&self, part_number: i64) -> ChecksumInfo {
        for sum in self.checksums.iter() {
            if sum.part_number as i64 == part_number {
                // Return the checksum
                return sum.clone();
            }
        }
        ChecksumInfo { algorithm: DEFAULT_BITROT_ALGORITHM, ..Default::default() }
    }
}
