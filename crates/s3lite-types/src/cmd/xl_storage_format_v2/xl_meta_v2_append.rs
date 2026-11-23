use s3lite_msgp as msgp;
use crate::prelude::Result;
use crate::cmd::xl_storage_format_v2::constants::{XL_HEADER, XL_HEADER_VERSION, XL_META_VERSION, XL_VERSION_CURRENT};
use crate::cmd::xl_storage_format_v2::sys_meta::{append_meta_crc, meta_data_pool_get, meta_data_pool_put};
use crate::cmd::xl_storage_format_v2::XlMetaV2;

impl XlMetaV2 {
/// AppendTo will marshal the data in z and append it to the provided slice.
    pub fn append_to(&self, destination: Vec<u8>) -> Result<Vec<u8>> {
        let x = self;
        let mut destination = destination;
        let size = x.append_size_hint(destination.len());
        if destination.capacity() < size {
            let mut buffer = Vec::with_capacity(size);
            buffer.extend_from_slice(&destination);
            destination = buffer;
        }
        x.data.validate()?;

        destination.extend_from_slice(&XL_HEADER[..]);
        destination.extend_from_slice(&XL_VERSION_CURRENT[..]);
        // Add "bin 32" type header to always have enough space.
        // We will fill out the correct size when we know it.
        destination.extend_from_slice(&[0xc6, 0, 0, 0, 0]);
        let data_offset = destination.len();

        destination = msgp::append_uint(destination, XL_HEADER_VERSION as u64);
        destination = msgp::append_uint(destination, XL_META_VERSION as u64);
        destination = msgp::append_int(destination, x.versions.len() as i64);

        let mut temporary = meta_data_pool_get();
        for ver in x.versions.iter() {
            // Add header
            temporary.clear();
            temporary = ver.header.encode_msg(temporary);
            destination = msgp::append_bytes(destination, &temporary);

            // Add full meta
            destination = msgp::append_bytes(destination, &ver.meta);
        }
        meta_data_pool_put(temporary); // defer metaDataPoolPut(tmp)

        // Update size...
        let length = (destination.len() - data_offset) as u32;
        destination[data_offset - 4..data_offset].copy_from_slice(&length.to_be_bytes());

        append_meta_crc(&mut destination, data_offset);
        destination.extend_from_slice(&x.data);
        Ok(destination)
    }

/// The size AppendTo needs when appending to a buffer that holds `dstLen` bytes already.
    pub(super) fn append_size_hint(&self, dst_len: usize) -> usize {
        // Header...
        let mut size = XL_HEADER.len() + XL_VERSION_CURRENT.len() + msgp::ARRAY_HEADER_SIZE + dst_len + 3 * msgp::UINT32_SIZE;
        // Existing + Inline data
        size += dst_len + self.data.len();
        // Versions...
        for ver in self.versions.iter() {
            size += 32 + ver.meta.len();
        }
        size
    }
}
