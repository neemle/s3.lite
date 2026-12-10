use super::*;

pub(super) struct SpeedTestPeerReplies {
    pub(super) replies: Mutex<VecDeque<Vec<SpeedTestResult>>>,
    pub(super) concurrency: Mutex<Vec<isize>>,
}

s3lite_service_core::impl_hub_any!(SpeedTestPeerReplies);

pub(super) const BENCHMARK_NODE: &str = "metrics-node:9000";
pub(super) const BENCHMARK_ENDPOINT: &str = "http://metrics-node:9000";

#[async_trait::async_trait]
impl IamPeerBroadcast for SpeedTestPeerReplies {
    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _temp: bool) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl IamAccountPeerBroadcast for SpeedTestPeerReplies {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl BucketMetadataBroadcast for SpeedTestPeerReplies {
    async fn load_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_bucket_metadata(&self, _ctx: &Ctx, _bucket_name: &str) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_transition_tier_config(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn delete_upload_id(&self, _ctx: &Ctx, _upload_id: &str) {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl PoolTopologyBroadcast for SpeedTestPeerReplies {
    async fn reload_pool_meta(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn stop_rebalance(&self, _ctx: &Ctx) {
        panic!("unexpected peer operation during a speed test")
    }

    async fn load_rebalance_meta(&self, _ctx: &Ctx, _start_rebalance: bool) {
        panic!("unexpected peer operation during a speed test")
    }
}

#[async_trait::async_trait]
impl ServiceControlBroadcast for SpeedTestPeerReplies {
    async fn signal_config_reload(&self, _sub_sys: &str) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn signal_service_v2(
        &self,
        _signal: ServiceSignal,
        _dry_run: bool,
        _exec_at: Option<Timestamp>,
    ) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn service_freeze(&self, _ctx: &Ctx, _freeze: bool) -> Vec<NotificationPeerErr> {
        panic!("unexpected peer operation during a speed test")
    }

    async fn reload_site_replication_config(&self, _ctx: &Ctx) -> Vec<Option<anyhow::Error>> {
        panic!("unexpected peer operation during a speed test")
    }
}

