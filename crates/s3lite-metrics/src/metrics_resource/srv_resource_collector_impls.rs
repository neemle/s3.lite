use crate::cmd::GLOBAL_CONTEXT;
use s3lite_promkit as prom;
use crate::cmd::{
    SrvResourceCollector,
    drain_samples, report_metrics,
};
use async_trait::async_trait;

#[async_trait]
impl prom::SampleSource for SrvResourceCollector {
    // samples is called on every scrape.
    async fn samples(&self) -> Vec<prom::Sample> {
        // Call peer api to fetch metrics
        let peers = async {
            let Some(notif_sys) = self.app.notify.notification_sys.read().clone() else { return Vec::new() };
            drain_samples(notif_sys.get_resource_metrics(&GLOBAL_CONTEXT).await).await
        };
        let (local, peers) = tokio::join!(drain_samples(Some(report_metrics(self.app.host_ports(), &GLOBAL_CONTEXT.clone(), self.metrics_groups.clone()))), peers);
        [local, peers].concat()
    }
}
