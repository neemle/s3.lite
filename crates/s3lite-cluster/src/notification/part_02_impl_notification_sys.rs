use s3lite_types::reloc::iam::IAMUserType;
use s3lite_service_core::cmd::NotificationPeerErr;
use s3lite_service_core::cmd::NotificationSys;
use s3lite_service_core::cmd::ServiceSignal::ServiceReloadDynamic;
use s3lite_service_core::cmd::with_n_peers;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;

impl NotificationSys {
    // DeletePolicy - deletes policy across all peers.
    pub async fn delete_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        let policy_name = policy_name.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let policy_name = policy_name.clone();
            Box::pin(async move { client.delete_policy(&ctx, &policy_name).await })
        }).await
    }

    // LoadPolicy - reloads a specific modified policy across all peers
    pub async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Vec<NotificationPeerErr> {
        let policy_name = policy_name.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let policy_name = policy_name.clone();
            Box::pin(async move { client.load_policy(&ctx, &policy_name).await })
        }).await
    }

    // LoadPolicyMapping - reloads a policy mapping across all peers
    pub async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Vec<NotificationPeerErr> {
        let user_or_group = user_or_group.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let user_or_group = user_or_group.clone();
            Box::pin(async move { client.load_policy_mapping(&ctx, &user_or_group, user_type, is_group).await })
        }).await
    }

    // DeleteUser - deletes a specific user across all peers
    pub async fn delete_user(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        let access_key = access_key.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let access_key = access_key.clone();
            Box::pin(async move { client.delete_user(&ctx, &access_key).await })
        }).await
    }

    // LoadUser - reloads a specific user across all peers
    pub async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, temp: bool) -> Vec<NotificationPeerErr> {
        let access_key = access_key.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let access_key = access_key.clone();
            Box::pin(async move { client.load_user_by_access_key(&ctx, &access_key, temp).await })
        }).await
    }

    // LoadGroup - loads a specific group on all peers.
    pub async fn load_group(&self, ctx: &Ctx, group: &str) -> Vec<NotificationPeerErr> {
        let group = group.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let group = group.clone();
            Box::pin(async move { client.load_group(&ctx, &group).await })
        }).await
    }

    // DeleteServiceAccount - deletes a specific service account across all peers
    pub async fn delete_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        let access_key = access_key.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let access_key = access_key.clone();
            Box::pin(async move { client.delete_service_account(&ctx, &access_key).await })
        }).await
    }

    // LoadServiceAccount - reloads a specific service account across all peers
    pub async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Vec<NotificationPeerErr> {
        let access_key = access_key.to_string();
        self.call_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let access_key = access_key.clone();
            Box::pin(async move { client.load_service_account(&ctx, &access_key).await })
        }).await
    }

    // BackgroundHealStatus - returns background heal status of all peers
    pub async fn background_heal_status(&self, ctx: &Ctx) -> (Vec<admin_types::BgHealState>, Vec<NotificationPeerErr>) {
        self.collect_from_peers(ctx, with_n_peers(self.peer_clients.len()), |client, ctx| Box::pin(async move { client.background_heal_status(&ctx).await })).await
    }

    // SignalConfigReload reloads requested sub-system on a remote peer dynamically.
    pub async fn signal_config_reload(&self, sub_sys: &str) -> Vec<NotificationPeerErr> {
        let sub_sys = sub_sys.to_string();
        self.call_peers(&GLOBAL_CONTEXT, with_n_peers(self.peer_clients.len()), move |client, _| {
            let sub_sys = sub_sys.clone();
            Box::pin(async move { client.signal_service(ServiceReloadDynamic, &sub_sys, false, None).await })
        }).await
    }
}
