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
