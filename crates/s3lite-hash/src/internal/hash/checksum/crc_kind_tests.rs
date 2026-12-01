//! The digest size of each CRC flavour, which drives the stored form of a checksum.
use super::*;

#[test]
fn the_two_crc32_flavours_are_four_bytes_and_the_nvme_one_is_eight() {
    assert_eq!(CrcKind::Ieee.size(), 4);
    assert_eq!(CrcKind::Castagnoli.size(), 4);
    assert_eq!(CrcKind::Nvme.size(), 8);
}
