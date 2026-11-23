use s3lite_ports::ports::locking::RWLocker;
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::internal::dsync;
use crate::internal::logger;
use parking_lot::RwLock as RWMutex;
use siphasher::sip::SipHasher24;
use std::hash::Hasher;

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
