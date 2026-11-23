use crate::erasure::ErasureObjects;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, Type, api};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;
use crate::internal::logger;

// Add erasure set information to the current context
pub fn audit_object_erasure_set(ctx: &Ctx, api: &str, object: &str, set: &ErasureObjects) {
    if logger::audit_targets().is_empty() {
        return;
    }

    let op = AuditObjectOp {
        name: decode_dir_object(object),
        pool: set.pool_index as i32 + 1,
        set: set.set_index as i32 + 1,
    };

    logger::get_req_info(ctx).append_tags(api, &op.string());
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "auditObjectOp")]
pub struct AuditObjectOp {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "poolId")]
    pub pool: i32,
    #[serde(rename = "setId")]
    pub set: i32,
}

impl AuditObjectOp {
    pub fn string(&self) -> String {
        let op = self;
        // Flatten the auditObjectOp
        format!("name={},pool={},set={}", op.name, op.pool, op.set)
    }
}
