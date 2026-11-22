//! Items lowered out of `cmd/veeam_sos_api` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::BucketsState;
use s3lite_ctx::Ctx;
// "bytes", "context", "encoding/xml", "io", "os", "strings"
// "internal/logger"
use crate::internal::logger;

pub const SYSTEM_XML_OBJECT: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml";

pub const CAPACITY_XML_OBJECT: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml";

pub const VEEAM_AGENT_SUBSTR: &str = "APN/1.0 Veeam/1.0";

pub fn is_veeam_sosapi_object(object: &str) -> bool {
    matches!(object, SYSTEM_XML_OBJECT | CAPACITY_XML_OBJECT)
}

// isVeeamClient - returns true if the request is from Veeam client.
pub fn is_veeam_client(ctx: &Ctx) -> bool {
    logger::get_req_info(ctx).is_some_and(|ri| ri.user_agent.contains(VEEAM_AGENT_SUBSTR))
}

/// What the SOS API answers read: the quota system of the bucket state and the object layer the capacity comes from.
#[derive(Clone, Copy)]
pub struct VeeamHost<'a> {
    pub buckets: &'a BucketsState,
    pub api: &'a dyn ObjectLayer,
}
