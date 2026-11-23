use crate::prelude::Result;
use anyhow::anyhow;
use crate::err_sr_invalid_request;
use crate::s3_client::pkg::set;
use crate::site_replication::peer_site_info::PeerSiteInfo;

/// The sites an add request joins to the setup, and what was learned about them.
pub(super) struct PeerJoinPlan {
    pub(super) sites: Vec<PeerSiteInfo>,
    pub(super) self_index: usize,
    pub(super) local_has_buckets: bool,
    pub(super) non_local_peer_with_buckets: String,
    pub(super) current_deployment_ids: set::StringSet,
}

impl PeerJoinPlan {
pub(super) fn local_site(&self) -> &PeerSiteInfo {
        &self.sites[self.self_index]
    }

/// For an add request either all clusters must be empty or the local cluster must be the only one having some buckets.
    pub(super) fn check_data_placement(&self) -> Result<()> {
        if self.non_local_peer_with_buckets.is_empty() {
            return Ok(());
        }
        if self.local_has_buckets {
            return Err(err_sr_invalid_request(anyhow!("only one cluster may have data when configuring site replication")));
        }
        Err(err_sr_invalid_request(anyhow!("please send your request to the cluster containing data/buckets: {}", self.non_local_peer_with_buckets)))
    }
}
