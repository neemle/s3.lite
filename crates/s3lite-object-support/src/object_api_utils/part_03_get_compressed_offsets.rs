use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::sync_read_from;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;




// GetObjectReader / PutObjReader (moved down into s3lite-types, W3 relocation R2).
pub use s3lite_types::reloc::readers::{GetObjectReader, new_put_obj_reader, PutObjReader, SealMD5CurrFn, seal_e_tag, seal_e_tag_fn};











// SyncGetObjectReader adapts a GetObjectReader to a blocking Read + Close (std::io::Read + IoCloser),
// for sync consumers such as the S3 Select object reader.
pub struct SyncGetObjectReader(pub GetObjectReader);

impl std::io::Read for SyncGetObjectReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        sync_read_from(&mut self.0, buffer)
    }
}

impl xioutil::IoCloser for SyncGetObjectReader {
    fn close(&mut self) -> Result<()> {
        self.0.close()
    }
}











#[cfg(test)]
pub mod tests;
