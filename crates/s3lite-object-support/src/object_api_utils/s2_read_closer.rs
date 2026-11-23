use crate::*;
use s3lite_service_core::internal::http as xhttp;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_s2 as s2;
use s3lite_types::reloc::misc::{
    MPART_META_PREFIX, ROLLBACK_ID_KEY, clean_metadata, clean_metadata_keys, extract_e_tag,
    must_get_uuid, must_get_uuid_bytes, remove_standard_storage_class,
};
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR, has_suffix, is_valid_object_name,
    is_valid_object_prefix, retain_slash,
};
use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
use s3lite_crypto::internal::crypto::Type;
use s3lite_service_core::cmd::{
    STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES, STANDARD_EXCLUDE_COMPRESS_EXTENSIONS,
    metadata_encrypter, sync_read_from,
};
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use s3lite_kernel::domain::kernel::{net, wildcard};
use anyhow::{Context, Result, anyhow};
use s3lite_types::reloc::readers::{
    GetObjectReader, PutObjReader, SealMD5CurrFn, new_put_obj_reader, seal_e_tag, seal_e_tag_fn,
};
use std::sync::LazyLock;
use rand::{RngExt, SeedableRng};
use s3lite_rt::io;

// S2ReadCloser is the blocking `ReadCloser` view of an S2Compressed stream (what the object handlers hold on to).
pub(super) struct S2ReadCloser {
    pub(super) reader: std::sync::Mutex<s3lite_rt::io::PipeReader>,
    pub(super) pipe: s3lite_rt::io::PipeHandle,
}

impl io::ReadCloser for S2ReadCloser {
    fn read_into(&self, buffer: &mut [u8]) -> Result<usize> {
        use tokio::io::AsyncReadExt;
        let mut rd = self.reader.lock().unwrap();
        Ok(s3lite_rt::block_on(rd.read(buffer))?)
    }

    fn close(&self) -> Result<()> {
        self.pipe.close();
        Ok(())
    }
}
