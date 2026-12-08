use crate::prelude::{Result, default_vec};
use s3lite_ilm::PeerRESTClientRoot;
use std::sync::Arc;
use crate::{
    GLOBAL_CONTEXT, IAMUserType, NotificationPeerErr, ServiceReloadDynamic, ServiceSignal,
    admin_types,
};
use futures::future::BoxFuture;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::NotificationSys;
use crate::notification::notification_group::NotificationGroup;
use crate::notification::peer_notification::{peer_call_task, with_n_peers};

impl NotificationSys {
/// Calls `call` on every peer through `group` (each call on its own task, retried as the group says) and returns what
    /// the calls returned, at the index of their peer, next to the errors of the peers.
    pub(crate) async fn collect_from_peers<Output, Call>(&self, ctx: &Ctx, group: NotificationGroup, call: Call) -> (Vec<Output>, Vec<NotificationPeerErr>)
    where
        Output: Default + Send + 'static,
        Call: Fn(Arc<PeerRESTClient>, Ctx) -> BoxFuture<'static, Result<Output>> + Send + Sync + 'static,
    {
        let outputs: Arc<std::sync::Mutex<Vec<Output>>> = Arc::new(std::sync::Mutex::new(default_vec(self.peer_clients.len())));
        let call = Arc::new(call);
        for (index, client) in self.peer_clients.iter().enumerate() {
            let (peer, call_ctx, call, outputs) = (client.clone(), ctx.clone(), call.clone(), outputs.clone());
            group.spawn(ctx, move || peer_call_task(call.clone(), peer.clone(), call_ctx.clone(), outputs.clone(), index), index, client.host.clone()).await;
        }
        let errs = group.wait().await;
        let outputs = std::mem::take(&mut *outputs.lock().unwrap());
        (outputs, errs)
    }

/// Calls `call` on every peer through `group` and returns the errors of the peers.
    pub(crate) async fn call_peers<Call>(&self, ctx: &Ctx, group: NotificationGroup, call: Call) -> Vec<NotificationPeerErr>
    where
        Call: Fn(Arc<PeerRESTClient>, Ctx) -> BoxFuture<'static, Result<()>> + Send + Sync + 'static,
    {
        self.collect_from_peers(ctx, group, call).await.1
    }

/// Asks every peer for a piece of node information; the entry of a peer that cannot answer carries the error.
    pub(crate) async fn query_nodes<Info, Call>(&self, ctx: &Ctx, call: Call) -> Vec<Info>
    where
        Info: admin_types::NodeInfo + Default + Send + 'static,
        Call: Fn(Arc<PeerRESTClient>, Ctx) -> BoxFuture<'static, Result<Info>> + Send + Sync + 'static,
    {
        let replies: Arc<std::sync::Mutex<Vec<Info>>> = Arc::new(std::sync::Mutex::new(default_vec(self.peer_clients.len())));
        let group = errgroup::with_n_errs(self.peer_clients.len());
        let call = Arc::new(call);
        for (index, client) in self.peer_clients.iter().enumerate() {
            let (peer, call_ctx, call, replies) = (client.clone(), ctx.clone(), call.clone(), replies.clone());
            group.spawn(async move {
                let info = call(peer, call_ctx).await?;
                replies.lock().unwrap()[index] = info;
                Ok(())
            }, index);
        }

        for (index, error) in group.wait().await.iter().enumerate() {
            if let Some(error) = error {
                self.add_node_err(&mut replies.lock().unwrap()[index], &self.peer_clients[index], error);
            }
        }
        let replies = std::mem::take(&mut *replies.lock().unwrap());
        replies
    }

/// Runs `query` against every peer, concurrently, and collects the replies at the index of their peer.
    pub(crate) async fn gather_from_peers<Reply, Query>(&self, query: Query) -> Vec<Reply>
    where
        Reply: Default + Send + 'static,
        Query: Fn(Arc<PeerRESTClient>) -> BoxFuture<'static, Reply> + Send + Sync + 'static,
    {
        let replies: Arc<std::sync::Mutex<Vec<Reply>>> = Arc::new(std::sync::Mutex::new(default_vec(self.peer_clients.len())));
        let query = Arc::new(query);
        let mut queries = tokio::task::JoinSet::new();
        for (index, client) in self.peer_clients.iter().enumerate() {
            let (peer, query, replies) = (client.clone(), query.clone(), replies.clone());
            queries.spawn(async move {
                let reply = query(peer).await;
                replies.lock().unwrap()[index] = reply;
            });
        }
        while queries.join_next().await.is_some() {}
        let replies = std::mem::take(&mut *replies.lock().unwrap());
        replies
    }
}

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

impl NotificationSys {
// SignalService - calls signal service RPC call on all peers.

    // SignalServiceV2 - calls signal service RPC call on all peers with v2 API
    pub async fn signal_service_v2(&self, signal: ServiceSignal, dry_run: bool, exec_at: Option<Timestamp>) -> Vec<NotificationPeerErr> {
        self.call_peers(&GLOBAL_CONTEXT, with_n_peers(self.peer_clients.len()), move |client, _| {
            let exec_at = exec_at.clone();
            Box::pin(async move { client.signal_service(signal, "", dry_run, exec_at.as_ref()).await })
        }).await
    }
}

// errPeerNotReachable lives in s3lite-rpc-client (cmd::peer_rest_client), next to the client that returns it.
