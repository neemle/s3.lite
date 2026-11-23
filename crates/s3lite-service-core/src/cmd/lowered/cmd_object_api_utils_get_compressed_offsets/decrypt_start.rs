use crate::internal::http as xhttp;
use crate::cmd::{
    BlocksRequest,
    HostPorts, decrypt_blocks_request_r,
};
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use crate::cmd::lowered::cmd_object_api_utils_get_compressed_offsets::sync_io_reader::SyncIoReader;

/// Where the decrypter of a read starts: the block sequence number and the index of the first part.
#[derive(Clone, Copy)]
pub struct DecryptStart {
    pub sequence_number: u32,
    pub first_part: usize,
}

impl DecryptStart {
    /// Attaches the decrypter on the reader of the stored stream.
    pub async fn attach(self, config: HostPorts<'static>, input_reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, headers: &::http::HeaderMap, oi: &ObjectInfo) -> Result<Box<dyn std::io::Read + Send>> {
        let copy_source = !headers
            .get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("").is_empty();
        decrypt_blocks_request_r(config, Box::new(SyncIoReader(input_reader)), headers, BlocksRequest { seq_number: self.sequence_number, part_start: self.first_part, object_info: oi, copy_source }).await
    }
}
