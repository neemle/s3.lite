use crate::cmd::meta_decrypter::{MetaDecrypter, NoDecrypter};
use crate::cmd::object_api_datatypes::{ObjectInfo, ReplicateObjectInfo, TransitionedObject};
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::domain::types::typed_errors::RequestError;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication::{StatusType, VersionPurgeStatusType};
use crate::internal::{crypto, hash};
use crate::reloc::api_errors::TamperError;
use crate::reloc::misc::{COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2};
use crate::reloc::replication::REPLICATION_RESET;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(super) struct FailsWith(pub(super) fn() -> anyhow::Error);

impl MetaDecrypter for FailsWith {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, _input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err((self.0)())
    }
}
