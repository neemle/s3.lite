use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;
use crate::cmd::{
    COMP_READ_AHEAD_BUFFERS, COMP_READ_AHEAD_BUF_SIZE, COMP_READ_AHEAD_SIZE,
    HostPorts,
};
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use std::sync::Arc;
use anyhow::Result;
use s3lite_types::reloc::readers::GetObjectReader;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::compressed_start::CompressedStart;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::cleanups::Cleanups;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::obj_reader_fn::ObjReaderFn;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_read_request::ObjectReadRequest;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::decrypt_start::DecryptStart;

/// The read of a compressed object (decrypting first when it is encrypted as well).
pub struct CompressedRead {
    pub config: HostPorts<'static>,
    pub object_info: ObjectInfo,
    pub is_encrypted: bool,
    pub decrypt_start: DecryptStart,
    pub decrypt_skip: i64,
    pub stored_offset: i64,
    pub decompressed_offset: i64,
    pub decompressed_length: i64,
    /// The read does not start at the beginning of the object.
    pub mid_stream: bool,
}

impl CompressedRead {
    /// The plan of the read next to the offset and length of the stored stream it needs.
    pub async fn plan(request: &ObjectReadRequest<'_>) -> Result<(CompressedRead, i64, i64)> {
        let object_info = request.object_info;
        // firstPart is an index to Parts slice,
        // make sure that PartNumber uses the
        // index value properly.
        let first_part = if request.part_number > 0 { (request.part_number - 1) as usize } else { 0 };

        // If compressed, we start from the beginning of the part.
        // Read the decompressed size from the meta.json.
        let actual_size = object_info.get_actual_size()?;
        let mut plan = CompressedRead {
            config: request.config,
            object_info: object_info.clone(),
            is_encrypted: request.is_encrypted,
            decrypt_start: DecryptStart { sequence_number: 0, first_part },
            decrypt_skip: 0,
            stored_offset: 0,
            decompressed_offset: 0,
            decompressed_length: actual_size,
            mid_stream: false,
        };
        let mut length = object_info.size;
        if request.range.is_some() {
            length = plan.apply_range(request, actual_size).await?;
        }
        let stored_offset = plan.stored_offset;
        Ok((plan, stored_offset, length))
    }

    /// Narrows the plan to the requested range; returns the length of the stored stream it needs.
    pub async fn apply_range(&mut self, request: &ObjectReadRequest<'_>, actual_size: i64) -> Result<i64> {
        let (range_offset, range_length) = request.range.get_offset_length(actual_size)?;
        // In case of range based queries on multiparts, the offset and length are reduced.
        let decrypt_headers = request.is_encrypted.then_some(request.headers);
        let start = CompressedStart::locate(request.config, request.object_info, range_offset, decrypt_headers).await?;
        self.stored_offset = start.compressed_offset;
        self.decompressed_offset = start.part_skip;
        self.decrypt_start = DecryptStart { sequence_number: start.sequence_number, first_part: start.first_part_index };
        self.decrypt_skip = start.decrypt_skip;
        self.decompressed_length = range_length;
        self.mid_stream = range_offset > 0;
        Ok(request.object_info.size - self.stored_offset)
    }

    pub fn into_reader_fn(self) -> ObjReaderFn {
        let plan = Arc::new(self);
        Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
            let (plan, headers) = (plan.clone(), headers.clone());
            let reader: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(async move { plan.wrap(input_reader, &headers, cleanup_fns).await });
            reader
        })
    }

    pub async fn wrap(&self, mut input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) -> Result<GetObjectReader> {
        let cleanups = Cleanups(cleanup_fns);
        let mut object_info = self.object_info.clone();
        if self.is_encrypted {
            // Attach decrypter on inputReader
            let decrypted = self.decrypt_start.attach(self.config, input_reader, headers, &object_info).await?;
            let decrypted = if self.decrypt_skip > 0 { xioutil::new_skip_reader(decrypted, self.decrypt_skip) } else { decrypted };
            input_reader = Box::new(s3lite_rt::io::BlockingRead(decrypted));
            object_info.size = self.decompressed_length;
        }
        // Decompression reader.
        let mut reader_options: Vec<s2::ReaderOption> = Vec::new();
        if self.mid_stream {
            // We are not starting at the beginning, so ignore stream identifiers.
            reader_options.push(s2::reader_ignore_stream_identifier());
        }
        let mut s2_reader = s2::new_reader(input_reader, reader_options);
        // Apply the skipLen and limit on the decompressed stream.
        if self.decompressed_offset > 0 {
            // (a skip fails for a negative count only)
            s2_reader.skip(self.decompressed_offset).unwrap_or_default();
        }

        let mut reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(tokio::io::AsyncReadExt::take(s2_reader, self.decompressed_length.max(0) as u64));
        if self.decompressed_length > COMP_READ_AHEAD_SIZE {
            reader = Box::new(s3lite_rt::io::ReadAhead::spawn_async(reader, COMP_READ_AHEAD_BUFFERS, COMP_READ_AHEAD_BUF_SIZE));
        }
        object_info.size = self.decompressed_length;

        // Assemble the GetObjectReader
        Ok(GetObjectReader { obj_info: object_info, reader, clean_up_fns: cleanups.release(), once: std::sync::Once::new() })
    }
}
