use s3lite_promkit as prom;
use crate::cmd::{
    COMMIT_ID, SERVER_NAME, SRV_VERSION_INFO, SrvNodeCollector, VERSION,
    collect_metric,
    get_ordered_label_value_arrays,
};
use async_trait::async_trait;

#[async_trait]
impl prom::SampleSource for SrvNodeCollector {
    // samples is the Collect of the node collector, called on every scrape.
    async fn samples(&self) -> Vec<prom::Sample> {
        // Expose s3.lite's version information
        SRV_VERSION_INFO.with_label_values(&[VERSION, COMMIT_ID]).set(1.0);

        let mut out = Vec::new();
        for mg in self.metrics_groups.iter() {
            for metric in mg.get_value().await {
                let (mut labels, mut values) = get_ordered_label_value_arrays(&metric.variable_labels);
                values.push(self.host.node.local_node_name());
                labels.push(SERVER_NAME.to_string());
                collect_metric(metric, labels, values, &mut out);
            }
        }
        out
    }
}
