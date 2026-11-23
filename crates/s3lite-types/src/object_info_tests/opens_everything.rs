use crate::cmd::meta_decrypter::MetaDecrypter;
use crate::cmd::object_api_datatypes::ObjectInfo;

pub(super) struct OpensEverything;

impl MetaDecrypter for OpensEverything {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        assert!(ssec_key.is_empty() && base_key == "object-checksum");
        Ok(input)
    }
}
