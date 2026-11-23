use crate::cmd::*;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use crate::cmd::encryption_v1::decrypt_sse::decrypt_object_meta_no_header;

/// The host ports (they reach the KMS) open the sealed checksums of the objects `ToObjectInfo` converts. A wrapper, because the
/// bundle lives in `s3lite-host-ports` and the trait in `s3lite-types`.
#[derive(Clone, Copy)]
pub struct HostDecrypter<'a>(pub HostPorts<'a>);

impl s3lite_types::cmd::MetaDecrypter for HostDecrypter<'_> {
    fn decrypt_object_meta(&self, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> Result<Vec<u8>> {
        decrypt_object_meta_no_header(self.0, oi, ssec_key, base_key, input)
    }
}
