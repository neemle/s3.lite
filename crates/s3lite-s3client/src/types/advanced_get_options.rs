
// ---------------------------------------------------------------------------------------------
// Advanced (s3.lite internal) options

#[derive(Debug, Clone, Default)]
pub struct AdvancedGetOptions {
    pub replication_delete_marker: bool,
    pub is_replication_ready_for_delete_marker: bool,
    pub replication_proxy_request: String,
}
