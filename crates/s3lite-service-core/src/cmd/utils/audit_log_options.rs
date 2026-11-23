use crate::prelude::*;

// AuditLogOptions takes options for audit logging subsystem activity
#[derive(Debug, Clone, Default)]
pub struct AuditLogOptions {
    pub event: String,
    pub api_name: String,
    pub status: String,
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub error: String,
    pub tags: HashMap<String, String>,
}
