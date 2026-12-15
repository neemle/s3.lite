//! `Checksum::add_validated_crc_part`: merging part CRCs that were validated before, as if the contents were appended.
use s3lite_hash::internal::hash::{CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, Checksum, ChecksumType, new_checksum_from_data};

const DATA: &[u8] = b"a part and then another part";

fn of(checksum_type: ChecksumType, data: &[u8]) -> Checksum {
    new_checksum_from_data(checksum_type, data).expect("checksum")
}

#[test]
fn validated_parts_add_up_to_the_checksum_of_the_whole() {
    for checksum_type in [CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME] {
        let whole = of(checksum_type, DATA);
        for split in [0, 7, DATA.len()] {
            let (left, right) = DATA.split_at(split);
            let mut total = Checksum { type_: checksum_type, ..Default::default() };
            total.add_validated_crc_part(&of(checksum_type, left), left.len() as i64);
            assert_eq!(total.encoded, of(checksum_type, left).encoded, "the first part is taken as it is");
            total.add_validated_crc_part(&of(checksum_type, right), right.len() as i64);
            assert_eq!(total.raw, whole.raw, "{} split at {split}", checksum_type.string());
            assert_eq!(total.encoded, whole.encoded, "{} split at {split}", checksum_type.string());
        }
    }
}
