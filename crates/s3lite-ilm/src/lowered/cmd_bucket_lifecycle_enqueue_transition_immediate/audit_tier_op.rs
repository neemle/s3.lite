use crate::cmd::is_zero_i64;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "auditTierOp")]
pub struct AuditTierOp {
    #[serde(rename = "tier")]
    pub tier: String,
    #[serde(rename = "timeToResponseNS")]
    pub time_to_response_ns: i64,
    #[serde(rename = "tx", default, skip_serializing_if = "is_zero_i64")]
    pub output_bytes: i64,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl AuditTierOp {
pub fn string(&self) -> String {
        // flattening the auditTierOp{} for audit
        format!("tier:{},respNS:{},tx:{},err:{}", self.tier, self.time_to_response_ns, self.output_bytes, self.error)
    }
}
