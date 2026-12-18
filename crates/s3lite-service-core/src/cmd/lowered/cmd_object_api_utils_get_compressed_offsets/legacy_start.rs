//! The start of a ranged read of a compressed object as the translated code worked it out, kept as the oracle the
//! differential tests of the new start are held against.

use super::compressed_start::CompressedStart;
use super::object_reader::locate_in_index;
use crate::cmd::lowered::compression_index_decrypt::ObjectInfoCompressionIndex;
use crate::cmd::{HostPorts, SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE};
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::ObjectInfo;
use std::borrow::Cow;

pub(super) async fn locate(config: HostPorts<'static>, oi: &ObjectInfo, offset: i64, decrypt_headers: Option<&::http::HeaderMap>) -> CompressedStart {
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
        skip_with_index(&mut start, config, oi, index, decrypt_headers).await;
    }
    start
}

async fn skip_with_index(start: &mut CompressedStart, config: HostPorts<'static>, oi: &ObjectInfo, stored_index: &[u8], decrypt_headers: Option<&::http::HeaderMap>) {
    let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
    let index = match decrypt_headers.filter(|_| is_encrypted) {
        Some(headers) => match oi.compression_index_decrypt(config, stored_index, headers).await {
            Ok(index) => Cow::Owned(index),
            Err(_) => return,
        },
        None => Cow::Borrowed(stored_index),
    };
    let Some((compressed_block, uncompressed_block)) = locate_in_index(&index, start.part_skip) else { return };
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
