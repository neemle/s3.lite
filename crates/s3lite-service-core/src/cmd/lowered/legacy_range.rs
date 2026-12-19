//! The range of an encrypted stream that holds a range of the decrypted object as the translated code worked it
//! out: the oracle the differential tests of the transformation's plan are held against.

use super::encrypted_object_range::EncryptedRange;
use crate::cmd::{SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE};
use s3lite_sio as sio;

/// The sum of the sizes of the parts before the current one, as plain and as encrypted.
#[derive(Default)]
pub struct PartCursor {
    pub plain: i64,
    pub encrypted: i64,
}

impl PartCursor {
    pub fn skip(&mut self, plain_size: i64) {
        self.plain += plain_size;
        self.encrypted += sio::encrypted_size(plain_size as u64).unwrap_or_default() as i64;
    }

    /// The index of the part, from `first` on, that holds the offset; the cursor ends at the start of it.
    /// (The offset is validated, so it lies in the last part when no earlier one holds it.)
    pub fn find_part(&mut self, sizes: &[i64], first: usize, offset: i64) -> usize {
        let last = sizes.len().saturating_sub(1);
        for (index, size) in sizes.iter().copied().enumerate().take(last).skip(first) {
            if offset < self.plain + size {
                return index;
            }
            self.skip(size);
        }
        last
    }
}

/// The range (decrypted offset, length) of an object of the part sizes in the encrypted stream.
pub fn locate_encrypted_range(sizes: &[i64], off: i64, length: i64) -> EncryptedRange {
    // Locate the part containing the start of the required range
    let mut cursor = PartCursor::default();
    let part_start = cursor.find_part(sizes, 0, off);

    let sse_dare_enc_package_block_size: i64 = SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE;
    let start_pkg_num = (off - cursor.plain) / SSEDARE_PACKAGE_BLOCK_SIZE;
    // Now we can calculate the number of bytes to skip
    let skip_len = (off - cursor.plain) % SSEDARE_PACKAGE_BLOCK_SIZE;
    let enc_off = cursor.encrypted + start_pkg_num * sse_dare_enc_package_block_size;

    // Locate the part containing the end of the required range
    let end_offset = off + length - 1;
    let part_end = cursor.find_part(sizes, part_start, end_offset);
    let end_pkg_num = (end_offset - cursor.plain) / SSEDARE_PACKAGE_BLOCK_SIZE;
    // Compute endEncOffset with one additional DARE package (so
    // we read the package containing the last desired byte).
    // Check if the DARE package containing the end offset is a
    // full sized package (as the last package in the part may be
    // smaller)
    let last_part_size = sio::encrypted_size(sizes[part_end] as u64).unwrap_or_default() as i64;
    let end_enc_offset = std::cmp::min(cursor.encrypted + (end_pkg_num + 1) * sse_dare_enc_package_block_size, cursor.encrypted + last_part_size);
    // Set the sequence number as the starting package number of the requested block
    EncryptedRange { enc_off, enc_length: end_enc_offset - enc_off, skip_len, seq_number: start_pkg_num as u32, part_start }
}

