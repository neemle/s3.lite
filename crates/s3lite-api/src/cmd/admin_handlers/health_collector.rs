use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::object_perf::get_server_info;
use crate::cmd::admin_handlers::info_fetch::{get_kubernetes_info, get_tls_info};
use crate::cmd::admin_handlers::report_anonymizer::ReportAnonymizer;

/// The gathering of the health report: a section at a time, this node and its peers, and the report written to the
/// stream every time it has grown.
pub(crate) struct HealthCollector {
    pub app: &'static AppState,
    pub ctx: Ctx,
    pub object_api: Arc<dyn ObjectLayer>,
    pub query: url::Values,
    pub anonymizer: ReportAnonymizer,
    // Snapshot of the node name so no (non-Send) lock guard is held across await points.
    pub local_node_name: String,
    pub info: admin_types::HealthInfo,
    pub stream: mpsc::Sender<admin_types::HealthInfo>,
    /// Where the Kubernetes version is asked, when the server runs in a pod.
    pub kubernetes: Option<String>,
}

impl HealthCollector {
/// Gathers what the query asks for and writes the report to the stream; the stream closes when this ends.
    pub(crate) async fn run(mut self) {
        // Write first message with only version and deployment id populated
        self.publish().await;
        self.hardware_sections().await;
        self.service_sections().await;
    }

async fn hardware_sections(&mut self) {
        self.platform_info().await;
        self.cpus().await;
        self.partitions().await;
        self.net_info().await;
        self.os_info().await;
        self.mem_info().await;
        self.proc_info().await;
    }

async fn service_sections(&mut self) {
        self.server_config().await;
        self.sys_errors().await;
        self.sys_services().await;
        self.sys_config().await;
        self.server_info().await;
    }

// partialWrite
    pub(super) async fn publish(&self) {
        tokio::select! {
            _ = self.stream.send(self.info.clone()) => {}
            _ = self.ctx.cancelled() => {}
        }
    }

fn asked_for(&self, key: &str) -> bool {
        self.query.get_value(key) == "true"
    }

// getAndWritePlatformInfo
    async fn platform_info(&mut self) {
        if let Some(endpoint) = self.kubernetes.clone() {
            self.info.sys.kubernetes_info = get_kubernetes_info(&self.ctx, &endpoint).await;
            self.publish().await;
        }
    }

// getAndWriteCPUs
    async fn cpus(&mut self) {
        if !self.asked_for("syscpu") {
            return;
        }
        let local = admin_types::get_cp_us(&self.ctx, &self.local_node_name).await;
        let peers = self.app.notify.notification_sys.get_cp_us(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.cpu_info, std::iter::once(local).chain(peers));
        self.publish().await;
    }

// getAndWritePartitions
    async fn partitions(&mut self) {
        if !self.asked_for("sysdrivehw") {
            return;
        }
        let local = admin_types::get_partitions(&self.ctx, &self.local_node_name).await;
        let peers = self.app.notify.notification_sys.get_partitions(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.partitions, std::iter::once(local).chain(peers));
        self.publish().await;
    }

// getAndWriteNetInfo
    async fn net_info(&mut self) {
        if !self.asked_for(&admin_types::HEALTH_DATA_TYPE_SYS_NET.to_string()) {
            return;
        }
        // This node's own interfaces are not anonymized.
        self.info.sys.net_info.push(admin_types::get_net_info(&self.local_node_name, &self.app.infra.internode_interface.read()));
        let peers = self.app.notify.notification_sys.get_net_info(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.net_info, peers);
        self.publish().await;
    }

// getAndWriteOSInfo
    async fn os_info(&mut self) {
        if !self.asked_for("sysosinfo") {
            return;
        }
        let local = admin_types::get_os_info(&self.ctx, &self.local_node_name).await;
        let peers = self.app.notify.notification_sys.get_os_info(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.os_info, std::iter::once(local).chain(peers));
        self.publish().await;
    }

// getAndWriteMemInfo
    async fn mem_info(&mut self) {
        if !self.asked_for("sysmem") {
            return;
        }
        let local = admin_types::get_mem_info(&self.ctx, &self.local_node_name).await;
        let peers = self.app.notify.notification_sys.get_mem_info(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.mem_info, std::iter::once(local).chain(peers));
        self.publish().await;
    }

// getAndWriteProcInfo
    async fn proc_info(&mut self) {
        if !self.asked_for("sysprocess") {
            return;
        }
        let mut processes = vec![admin_types::get_proc_info(&self.ctx, &self.local_node_name).await];
        processes.extend(self.app.notify.notification_sys.get_proc_info(&self.ctx).await);
        for mut process in processes {
            self.anonymizer.process(&mut process);
            self.info.sys.proc_info.push(process);
        }
        self.publish().await;
    }

// getAndWriteSrvConfig
    async fn server_config(&mut self) {
        if !self.asked_for("minioconfig") {
            return;
        }
        self.info.srv.config = match read_server_config_with(self.app, &self.ctx, &*self.object_api, &[]).await {
            Err(err) => admin_types::SrvConfig { error: err.to_string(), ..Default::default() },
            Ok(config) => admin_types::SrvConfig { config: serde_json::to_value(config.redact_sensitive_info()).unwrap_or_default(), ..Default::default() },
        };
        self.publish().await;
    }

// getAndWriteSysErrors
    async fn sys_errors(&mut self) {
        if !self.asked_for(&admin_types::HEALTH_DATA_TYPE_SYS_ERRORS.to_string()) {
            return;
        }
        let local = admin_types::get_sys_errors(&self.ctx, &self.local_node_name).await;
        self.anonymizer.collect(&mut self.info.sys.sys_errs, [local]);
        self.publish().await;
        let peers = self.app.notify.notification_sys.get_sys_errors(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.sys_errs, peers);
        self.publish().await;
    }

// getAndWriteSysServices
    async fn sys_services(&mut self) {
        if !self.asked_for(&admin_types::HEALTH_DATA_TYPE_SYS_SERVICES.to_string()) {
            return;
        }
        let local = admin_types::get_sys_services(&self.ctx, &self.local_node_name).await;
        self.anonymizer.collect(&mut self.info.sys.sys_services, [local]);
        self.publish().await;
        let peers = self.app.notify.notification_sys.get_sys_services(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.sys_services, peers);
        self.publish().await;
    }

// getAndWriteSysConfig
    async fn sys_config(&mut self) {
        if !self.asked_for(&admin_types::HEALTH_DATA_TYPE_SYS_CONFIG.to_string()) {
            return;
        }
        let local = admin_types::get_sys_config(&self.ctx, &self.local_node_name).await;
        self.anonymizer.collect(&mut self.info.sys.sys_config, [local]);
        self.publish().await;
        let peers = self.app.notify.notification_sys.get_sys_config(&self.ctx).await;
        self.anonymizer.collect(&mut self.info.sys.sys_config, peers);
        self.publish().await;
    }

pub(super) async fn server_info(&mut self) {
        if !self.asked_for("minioinfo") {
            return;
        }
        let info_message = get_server_info(self.app, &self.ctx, false, true, None).await;
        self.info.srv.info = admin_types::SrvInfo {
            mode: info_message.mode.clone(),
            domain: info_message.domain.clone(),
            region: info_message.region.clone(),
            sqsarn: info_message.sqsarn.clone(),
            deployment_id: info_message.deployment_id.clone(),
            buckets: info_message.buckets.clone(),
            objects: info_message.objects.clone(),
            usage: info_message.usage.clone(),
            services: info_message.services.clone(),
            backend: info_message.backend.clone(),
            servers: info_message.servers.iter().map(|server| self.anonymizer.server(server)).collect(),
            tls: Some(get_tls_info(self.app.host_ports())),
            is_kubernetes: Some(is_kubernetes()),
            is_docker: Some(is_docker()),
            metrics: Some(self.realtime_metrics().await),
            ..Default::default()
        };
        self.publish().await;
    }

// getRealtimeMetrics: all realtime metrics except disk
    // disk metrics are already included under drive info of each server
    pub(super) async fn realtime_metrics(&self) -> admin_types::RealtimeMetrics {
        let mut metrics = RealtimeMetrics::default();
        let types = admin_types::MetricType(admin_types::METRICS_ALL.0 & !admin_types::METRICS_DISK.0);
        let local = collect_local_metrics(self.app, types.clone(), &CollectMetricsOpts::default()).await;
        metrics.merge(Some(&local));
        let remote_ctx = self.ctx.with_timeout(Duration::from_secs(1) / 2);
        let remote = collect_remote_metrics(&self.app.notify, self.app.host_ports(), &remote_ctx, types.clone(), &CollectMetricsOpts::default()).await;
        remote_ctx.cancel();
        metrics.merge(Some(&remote));
        for host in metrics.realtime_metrics.hosts.iter_mut() {
            *host = self.anonymizer.address(host);
        }
        metrics.by_host = std::mem::take(&mut metrics.by_host).into_iter().map(|(host, host_metrics)| (self.anonymizer.address(&host), host_metrics)).collect();
        metrics.legacy()
    }
}
