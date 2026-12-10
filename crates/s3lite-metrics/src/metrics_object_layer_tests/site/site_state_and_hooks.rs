use super::*;

#[async_trait::async_trait]
impl SiteReplicationState for SiteReport {
    fn is_enabled(&self) -> bool {
        true
    }

    fn site_name(&self) -> String {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for SiteReport {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteReport {
    async fn add_peer_clusters(
        &self,
        _replication: &ReplState,
        _psites: Vec<admin_types::PeerSite>,
        _options: admin_types::SRAddOptions,
    ) -> Result<admin_types::ReplicateAddStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn edit_peer_cluster(
        &self,
        _replication: &ReplState,
        _peer: admin_types::PeerInfo,
        _options: admin_types::SREditOptions,
    ) -> Result<admin_types::ReplicateEditStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn remove_peer_cluster(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<admin_types::ReplicateRemoveStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn site_replication_status(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRStatusInfo> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for SiteReport {
    async fn start_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn cancel_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for SiteReport {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn heal_with_leadership(
        &self,
        _replication: &ReplState,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _schedule: HealSchedule,
    ) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteReport {
    async fn peer_add_policy_handler(
        &self,
        _policy_name: &str,
        _new_policy: Option<policy::Policy>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_iam_user_change_handler(
        &self,
        _change: Option<admin_types::SRIAMUser>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_group_info_change_handler(
        &self,
        _change: Option<admin_types::SRGroupInfo>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_svc_acc_change_handler(
        &self,
        _change: Option<admin_types::SRSvcAccChange>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_policy_mapping_handler(
        &self,
        _mapping: Option<admin_types::SRPolicyMapping>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

