//! The start of a ranged read of a compressed object as the translated code worked it out, kept as the oracle the
//! differential tests of the new start are held against.

use super::compressed_start::CompressedStart;
use super::object_reader::locate_in_index;
use crate::cmd::{SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE};
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::ObjectInfo;

/// (for an index that is stored in the clear: the opening of a sealed one is the same code before and after)
pub(super) fn locate(oi: &ObjectInfo, offset: i64) -> CompressedStart {
    let mut start = CompressedStart::default();
    let mut cumulative_actual_size: i64 = 0;
    let mut skip_length: i64 = 0;
    for (part_index, part) in oi.parts.iter().enumerate() {
        cumulative_actual_size += part.actual_size;
        if cumulative_actual_size > offset {
            start.first_part_index = part_index;
            skip_length = cumulative_actual_size - part.actual_size;
            break;
        }
        start.compressed_offset += part.size;
    }
    start.part_skip = offset - skip_length;

    let index = oi.parts.get(start.first_part_index).map_or(&[][..], |part| part.index.as_slice());
    if start.part_skip > 0 && !index.is_empty() {
        skip_with_index(&mut start, oi, index);
    }
    start
}

fn skip_with_index(start: &mut CompressedStart, oi: &ObjectInfo, index: &[u8]) {
    let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
    let Some((compressed_block, uncompressed_block)) = locate_in_index(index, start.part_skip) else { return };
    if is_encrypted {
        const SSE_DARE_ENC_PACKAGE_BLOCK_SIZE: i64 = SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE;
        start.sequence_number = (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) as u32;
        start.decrypt_skip = compressed_block % SSEDARE_PACKAGE_BLOCK_SIZE;
        start.compressed_offset += (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) * SSE_DARE_ENC_PACKAGE_BLOCK_SIZE;
    } else {
        start.compressed_offset += compressed_block;
    }
    start.part_skip -= uncompressed_block;
}
