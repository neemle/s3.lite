use crate::vendor_names;
use s3lite_time::Timestamp;
use crate::types::ReplicationStatus;

#[derive(Debug, Clone, Default)]
pub struct AdvancedPutOptions {
    pub source_version_id: String,
    pub source_e_tag: String,
    pub replication_status: ReplicationStatus,
    pub source_m_time: Timestamp,
    pub replication_request: bool,
    pub retention_timestamp: Timestamp,
    pub tagging_timestamp: Timestamp,
    pub legalhold_timestamp: Timestamp,
    pub replication_validity_check: bool,
}

impl AdvancedPutOptions {
/// The s3.lite internal (replication) headers that are set.
    pub(super) fn headers(&self) -> Vec<(&'static str, String)> {
        let time = |timestamp: &Timestamp| if timestamp.is_zero() { String::new() } else { timestamp.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true) };
        let flag = |flag: bool| if flag { "true".to_string() } else { String::new() };
        let candidates = [
            ("X-Amz-Replication-Status", self.replication_status.0.to_string()),
            (vendor_names::SOURCE_MTIME.get(), time(&self.source_m_time)),
            (vendor_names::SOURCE_ETAG.get(), self.source_e_tag.clone()),
            (vendor_names::SOURCE_REPLICATION_REQUEST.get(), flag(self.replication_request)),
            (vendor_names::SOURCE_REPLICATION_CHECK.get(), flag(self.replication_validity_check)),
            (vendor_names::SOURCE_LEGAL_HOLD_TIMESTAMP.get(), time(&self.legalhold_timestamp)),
            (vendor_names::SOURCE_RETENTION_TIMESTAMP.get(), time(&self.retention_timestamp)),
            (vendor_names::SOURCE_TAGGING_TIMESTAMP.get(), time(&self.tagging_timestamp)),
        ];
        candidates.into_iter().filter(|(_, value)| !value.is_empty()).collect()
    }
}
