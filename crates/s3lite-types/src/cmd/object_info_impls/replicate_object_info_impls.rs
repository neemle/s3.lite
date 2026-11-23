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
use crate::cmd::object_info_impls::target_replication::target_replication_status_of;

impl ReplicateObjectInfo {
/// TargetReplicationStatus - returns replication status of a target
    pub fn target_replication_status(&self, arn: &str) -> replication::StatusType {
        target_replication_status_of(&self.replication_status_internal, arn)
    }
}
