use s3lite_types::cmd::MetaDecrypter;
use s3lite_types::cmd::ObjectInfo;

pub(super) struct FailsWith(pub(super) fn() -> anyhow::Error);

impl MetaDecrypter for FailsWith {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, _input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err((self.0)())
    }
}
