use s3lite_kernel::internal::ioutil as xioutil;
use crate::cmd::{
    HostPorts,
    get_decrypted_e_tag,
};
use crate::cmd::lowered::encrypted_object_range::ObjectInfoEncRange;
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use std::sync::Arc;
use anyhow::Result;
use s3lite_types::reloc::readers::GetObjectReader;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::cleanups::Cleanups;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::obj_reader_fn::ObjReaderFn;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::object_read_request::ObjectReadRequest;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::decrypt_start::DecryptStart;

/// The read of an encrypted object that is not compressed.
pub struct EncryptedRead {
    pub config: HostPorts<'static>,
    pub object_info: ObjectInfo,
    pub decrypt_start: DecryptStart,
    pub skip_length: i64,
    pub range_length: i64,
}

impl EncryptedRead {
    /// The plan of the read next to the offset and length of the stored stream it needs.
    pub fn plan(request: &ObjectReadRequest<'_>) -> Result<(EncryptedRead, i64, i64)> {
        let object_info = request.object_info;
        let (offset, length, skip_length, sequence_number, first_part, range_error) = object_info.get_decrypted_range(request.range.as_ref());
        if let Some(error) = range_error {
            return Err(error);
        }
        let (decrypted_size, size_error) = object_info.decrypted_size();
        if let Some(error) = size_error {
            return Err(error);
        }
        // (the range was checked against the same size by get_decrypted_range)
        let range_length = request.range.get_length(decrypted_size).unwrap_or_default();
        let plan = EncryptedRead { config: request.config, object_info: object_info.clone(), decrypt_start: DecryptStart { sequence_number, first_part }, skip_length, range_length };
        Ok((plan, offset, length))
    }

    // The closure performs decryption given a reader that returns the desired range of
    // encrypted bytes. The header parameter is used to provide encryption parameters.
    pub fn into_reader_fn(self) -> ObjReaderFn {
        let plan = Arc::new(self);
        Box::new(move |input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>| {
            let (plan, headers) = (plan.clone(), headers.clone());
            let reader: futures::future::BoxFuture<'static, Result<GetObjectReader>> = Box::pin(async move { plan.wrap(input_reader, &headers, cleanup_fns).await });
            reader
        })
    }

    pub async fn wrap(&self, input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, cleanup_fns: Vec<Box<dyn FnOnce() + Send>>) -> Result<GetObjectReader> {
        let cleanups = Cleanups(cleanup_fns);
        let mut object_info = self.object_info.clone();
        // Attach decrypter on inputReader
        let decrypted = self.decrypt_start.attach(self.config, input_reader, headers, &object_info).await?;
        object_info.e_tag = get_decrypted_e_tag(self.config, headers, &object_info, false).await;

        // Apply the skipLen and limit on the decrypted stream
        let reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> =
            Box::new(s3lite_rt::io::BlockingRead(std::io::Read::take(xioutil::new_skip_reader(decrypted, self.skip_length), self.range_length.max(0) as u64)));

        // Assemble the GetObjectReader
        Ok(GetObjectReader { obj_info: object_info, reader, clean_up_fns: cleanups.release(), once: std::sync::Once::new() })
    }
}
