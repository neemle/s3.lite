use s3lite_sio as sio;
use anyhow::anyhow;
use crate::cmd::erasure_metadata_impls::tier_refuses_delete_all;
use crate::cmd::meta_decrypter::MetaDecrypter;
use crate::cmd::object_api_datatypes::{MultipartInfo, ObjectInfo, ReplicateObjectInfo};
use crate::cmd::subsys_log::enc_log_if;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::reloc::api_errors::TamperError;
use crate::reloc::ilm::is_restored_object_on_disk;
use crate::reloc::misc::{COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2, kms_key_id_from_metadata};
use crate::reloc::replication::{
    REPLICATION_RESET, REPL_STATUS_REGEX, ReplicationState, replication_statuses_map,
    version_purge_statuses_map,
};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use crate::internal::bucket::{lifecycle, replication};
use crate::internal::{crypto, hash};

// The status the internal replication status text (`arn1=COMPLETED;arn2=FAILED;`) records for the target `arn`, empty when
// the target is not in it.
pub(super) fn target_replication_status_of(replication_status_internal: &str, arn: &str) -> replication::StatusType {
    REPL_STATUS_REGEX
        .captures_iter(replication_status_internal)
        .find(|target| &target[1] == arn)
        .map(|target| replication::StatusType(target[2].to_string()))
        .unwrap_or_default()
}

// logChecksumDecryptError - logs why the object checksum could not be opened, a mismatching
// secret key is the caller's mistake and not logged.
pub(super) fn log_checksum_decrypt_error(err: Error) {
    if !s3lite_errkit::has(&err, &crypto::SseError::SecretKeyMismatch) {
        enc_log_if(&GLOBAL_CONTEXT, err, &[]);
    }
}
