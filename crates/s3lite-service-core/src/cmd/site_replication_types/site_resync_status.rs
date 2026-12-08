use crate::cmd::*;
use crate::prelude::*;

// SiteResyncStatus captures current replication resync status for a target site
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteResyncStatus {
    #[serde(rename = "version", alias = "v")]
    pub version: i32,
    // Overall site status
    #[serde(rename = "st", alias = "ss")]
    pub status: ResyncStatusType,
    #[serde(rename = "dId", alias = "did")]
    pub depl_id: String,
    #[serde(rename = "buckets", alias = "bkts")]
    pub bucket_statuses: HashMap<String, ResyncStatusType>,
    #[serde(rename = "totbuckets", alias = "tb")]
    pub tot_buckets: i32,
    // embedded `TargetReplicationResyncStatus` (json:"currSt" msg:"cst")
    #[serde(rename = "currSt", alias = "cst")]
    pub target_replication_resync_status: TargetReplicationResyncStatus,
}

// embedded struct promotion
impl std::ops::Deref for SiteResyncStatus {
    type Target = TargetReplicationResyncStatus;
    fn deref(&self) -> &TargetReplicationResyncStatus {
        &self.target_replication_resync_status
    }
}

impl std::ops::DerefMut for SiteResyncStatus {
    fn deref_mut(&mut self) -> &mut TargetReplicationResyncStatus {
        &mut self.target_replication_resync_status
    }
}

impl SiteResyncStatus {
    // (s == nil is not representable)
    pub fn clone(&self) -> SiteResyncStatus {
        let source = self;
        let mut copy = SiteResyncStatus {
            version: source.version,
            status: source.status,
            depl_id: source.depl_id.clone(),
            bucket_statuses: HashMap::new(),
            tot_buckets: source.tot_buckets,
            target_replication_resync_status: source.target_replication_resync_status.clone(),
        };
        copy.bucket_statuses = HashMap::with_capacity(source.bucket_statuses.len());
        copy.bucket_statuses.extend(source.bucket_statuses.iter().map(|(k, bucket_status)| (k.clone(), *bucket_status)));
        copy
    }
}
