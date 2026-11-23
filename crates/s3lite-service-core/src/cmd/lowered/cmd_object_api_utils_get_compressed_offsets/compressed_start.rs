use crate::cmd::{
    HostPorts, SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE,
};
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::lowered::cmd_object_api_utils_impl_get_object_reader::ObjectInfoCompressionIndex;
use s3lite_crypto::internal::crypto;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_reader::locate_in_index;

/// Where a ranged read of a compressed object starts: in the stored (compressed) stream and in the decompressed one.
#[derive(Default)]
pub struct CompressedStart {
    pub compressed_offset: i64,
    pub part_skip: i64,
    pub first_part_index: usize,
    pub decrypt_skip: i64,
    pub sequence_number: u32,
}

impl CompressedStart {
    // Returns the compressed offset which should be skipped.
    // If encrypted offsets are adjusted for encrypted block headers/trailers.
    // Since de-compression is after decryption encryption overhead is only added to compressedOffset.
    // `decrypt_headers` is Some(request headers) when the stored part index is encrypted and must be decrypted
    // (awaited) before use, None when the index is stored in the clear.
    pub async fn locate(config: HostPorts<'static>, oi: &ObjectInfo, offset: i64, decrypt_headers: Option<&::http::HeaderMap>) -> CompressedStart {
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

        // Load index and skip more if feasible.
        if start.part_skip > 0
            && let Some(part) = oi.parts.get(start.first_part_index)
            && !part.index.is_empty()
        {
            start.skip_with_index(config, oi, &part.index, decrypt_headers).await;
        }
        start
    }

    /// Moves the start to the compression block that holds the part skip, as far as the stored index tells.
    pub async fn skip_with_index(&mut self, config: HostPorts<'static>, oi: &ObjectInfo, stored_index: &[u8], decrypt_headers: Option<&::http::HeaderMap>) {
        let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
        if !is_encrypted {
            if let Some((compressed_block, uncompressed_block)) = locate_in_index(stored_index, self.part_skip) {
                self.compressed_offset += compressed_block;
                self.part_skip -= uncompressed_block;
            }
            return;
        }
        let decrypted_index = match decrypt_headers {
            Some(headers) => oi.compression_index_decrypt(config, stored_index, headers).await,
            None => Ok(stored_index.to_vec()),
        };
        let Ok(index) = decrypted_index else { return };
        if let Some((compressed_block, uncompressed_block)) = locate_in_index(&index, self.part_skip) {
            // Encrypted.
            const SSE_DARE_ENC_PACKAGE_BLOCK_SIZE: i64 = SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE;
            // Number of full blocks in skipped area
            self.sequence_number = (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) as u32;
            // Skip this many inside a decrypted block to get to compression block start
            self.decrypt_skip = compressed_block % SSEDARE_PACKAGE_BLOCK_SIZE;
            // Skip this number of full blocks.
            self.compressed_offset += (compressed_block / SSEDARE_PACKAGE_BLOCK_SIZE) * SSE_DARE_ENC_PACKAGE_BLOCK_SIZE;
            // Skip this number of uncompressed bytes.
            self.part_skip -= uncompressed_block;
        }
    }
}
