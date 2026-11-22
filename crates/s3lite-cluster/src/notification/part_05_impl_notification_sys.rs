use std::sync::Arc;
use s3lite_metrics_types::CollectMetricsOpts;
use anyhow::Error;
use s3lite_api_vocabulary::MetricV2;
use std::sync::Mutex;
use s3lite_service_core::cmd::NotificationSys;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_service_core::cmd::RealtimeMetrics;
use s3lite_service_core::prelude::default_vec;
use s3lite_metrics::get_resource_metrics;
use s3lite_service_core::cmd::peer_log_ctx;
use s3lite_service_core::cmd::peers_log_once_if;
use tokio::sync::mpsc;
use s3lite_admin_types as admin_types;
use s3lite_kernel::pkg::sync::errgroup;
use s3lite_ctx::Ctx;

impl NotificationSys {

    // GetNetInfo - Network information
    pub async fn get_net_info(&self, ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_net_info(&ctx).await })).await
    }

    // GetPartitions - Disk partition information
    pub async fn get_partitions(&self, ctx: &Ctx) -> Vec<admin_types::Partitions> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_partitions(&ctx).await })).await
    }

    // GetOSInfo - Get operating system's information
    pub async fn get_os_info(&self, ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_os_info(&ctx).await })).await
    }

    // getMetrics - Get metrics from all peers.
    pub async fn get_metrics(&self, ctx: &Ctx, metric_type: admin_types::MetricType, options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        let reply: Arc<Mutex<Vec<RealtimeMetrics>>> = Arc::new(Mutex::new(default_vec(self.peer_clients.len())));

        let group = errgroup::with_n_errs(self.peer_clients.len());
        for (index, client) in self.peer_clients.iter().enumerate() {
            let host = client.host.string();
            if !options.hosts.is_empty()
                && !options.hosts.contains(&host) {
                    continue;
                }

            let (client, ctx2, reply2, opts2) = (client.clone(), ctx.clone(), reply.clone(), options.clone());
            group.go(async move {
                let info = client.get_metrics(&ctx2, metric_type, opts2).await?;
                reply2.lock().unwrap()[index] = info;
                Ok(())
            }, index);
        }

        for (index, error) in group.wait().await.iter().enumerate() {
            if let Some(error) = error {
                reply.lock().unwrap()[index].realtime_metrics.errors = vec![format!("{}: {} (rpc)", self.peer_clients[index].string(), error)];
            }
        }
        
        std::mem::take(&mut *reply.lock().unwrap())
    }

    // GetResourceMetrics - gets the resource metrics from all nodes excluding self.
    pub async fn get_resource_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.stream_peer_metrics(ctx, |client, ctx| Box::pin(async move { client.get_resource_metrics(&ctx).await })).await
    }

    // GetSysConfig - Get information about system config
    // (only the config that are of concern to s3.lite)
    pub async fn get_sys_config(&self, ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_sys_config(&ctx).await })).await
    }

    // GetSysServices - Get information about system services
    // (only the services that are of concern to s3.lite)
    pub async fn get_sys_services(&self, ctx: &Ctx) -> Vec<admin_types::SysServices> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_se_linux_info(&ctx).await })).await
    }

    pub fn add_node_err(&self, node_info: &mut dyn admin_types::NodeInfo, peer_client: &Arc<PeerRESTClient>, err: &Error) {
        let address = peer_client.host.string();
        let ctx = peer_log_ctx(&GLOBAL_CONTEXT, "remotePeer", &address);
        peers_log_once_if(&ctx, Some(err), &("add-node-err-".to_string() + &address), &[]);
        node_info.set_addr(&address);
        node_info.set_error(&err.to_string());
    }

    // GetSysErrors - Memory information
    pub async fn get_sys_errors(&self, ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_sys_errors(&ctx).await })).await
    }

    // GetMemInfo - Memory information
    pub async fn get_mem_info(&self, ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_mem_info(&ctx).await })).await
    }

    // GetProcInfo - Process information
    pub async fn get_proc_info(&self, ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_proc_info(&ctx).await })).await
    }
}

