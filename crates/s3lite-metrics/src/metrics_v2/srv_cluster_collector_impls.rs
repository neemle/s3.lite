use crate::cmd::GLOBAL_CONTEXT;
use s3lite_promkit as prom;
use crate::cmd::{
    SrvClusterCollector, report_metrics,
};
use async_trait::async_trait;
use crate::metrics_v2::metrics_handler::{drain_samples};

#[async_trait]
impl prom::SampleSource for SrvClusterCollector {
    // samples is called on every scrape.
    async fn samples(&self) -> Vec<prom::Sample> {
        // Call peer api to fetch metrics
        let peers = async {
            let Some(notif_sys) = self.app.notify.notification_sys.read().clone() else { return Vec::new() };
            drain_samples(notif_sys.get_cluster_metrics(&GLOBAL_CONTEXT).await).await
        };
        let (local, peers) = tokio::join!(drain_samples(Some(report_metrics(self.app.host_ports(), &GLOBAL_CONTEXT.clone(), self.metrics_groups.clone()))), peers);
        [local, peers].concat()
    }
}
