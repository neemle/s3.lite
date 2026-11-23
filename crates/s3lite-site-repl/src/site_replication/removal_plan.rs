use std::collections::HashMap;
use crate::admin_types;

/// What a remove request takes out of the site replication setup.
pub(super) struct RemovalPlan {
    pub(super) sites: Vec<admin_types::PeerInfo>,
    pub(super) endpoints: Vec<String>,
    pub(super) remaining_peers: HashMap<String, admin_types::PeerInfo>,
}

impl RemovalPlan {
pub(super) fn site_name(&self, deployment_id: &str) -> String {
        self.sites.iter().find(|site| site.deployment_id == deployment_id).map(|site| site.name.clone()).unwrap_or_default()
    }
}
