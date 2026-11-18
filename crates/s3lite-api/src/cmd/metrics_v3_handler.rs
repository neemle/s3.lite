//! PORT OF go-src/cmd/metrics-v3-handler.go (251 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use axum::response::{IntoResponse, Response};
use ::http::StatusCode;
use s3lite_promkit as prom;

pub(crate) struct MetricsV3Server {
    pub metrics_data: Arc<MetricsV3Collection>,
}

pub(crate) fn new_metrics_v3_server(app: &'static AppState) -> MetricsV3Server {
    let metric_groups = Arc::new(new_metric_groups(app));
    MetricsV3Server { metrics_data: metric_groups }
}

/// What a metrics v3 request asks for.
pub(crate) enum V3Answer {
    NotFound,
    /// The list of the metrics a path would return.
    List(Vec<MetricDisplay>),
    /// The Prometheus text exposition of the matching metric groups.
    Scrape(Vec<u8>),
}

/// metricDisplay - contains info on a metric for display purposes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "metricDisplay")]
pub(crate) struct MetricDisplay {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "help")]
    pub help: String,
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "labels")]
    pub labels: Vec<String>,
}

impl MetricDisplay {

    pub(crate) fn table_row(&self) -> String {
        let mut labels = self.labels.join(",");
        if labels == "" {
            labels = "".to_string();
        } else {
            labels = "`".to_string() + &labels + "`";
        }
        format!("| `{}` | `{}` | {} | {} |\n", self.name, self.type_, self.help, labels)
    }
}

impl MetricsV3Server {
    /// listMetrics - lists all the metrics that could be returned for the requested path.
    ///
    /// FIXME: It currently only lists `srv_` prefixed metrics.
    pub(crate) fn list_metrics(&self, path: &str) -> Option<Vec<MetricDisplay>> {
        // First collect all matching MetricsGroup's
        let mut matching_mg: HashMap<CollectorPath, Arc<MetricsGroup>> = HashMap::new();
        for coll_path in &self.metrics_data.collector_paths {
            if coll_path.is_descendant_of(path) {
                if let Some(v) = self.metrics_data.mg_map.get(coll_path) {
                    matching_mg.insert(*coll_path, v.clone());
                } else if let Some(v) = self.metrics_data.bucket_mg_map.get(coll_path) {
                    matching_mg.insert(*coll_path, v.clone());
                }
            }
        }
        if matching_mg.is_empty() {
            return None;
        }
        let mut metrics: Vec<MetricDisplay> = Vec::new();
        for collector_path_v in &self.metrics_data.collector_paths {
            let Some(mg) = matching_mg.get(collector_path_v) else { continue };
            let common_labels: Vec<String> = mg.extra_labels.keys().cloned().collect();
            for d in &mg.descriptors {
                let mut labels = d.variable_labels.clone();
                labels.extend(common_labels.iter().cloned());
                metrics.push(MetricDisplay { name: mg.metric_fqn(d.name.clone()), help: d.help.clone(), type_: metric_type_string(d.type_), labels: labels });
            }
        }
        Some(metrics)
    }

    /// The answer for a path: all metrics of the collector paths below it. Every group whose collector path is a
    /// descendant of `path` is gathered, so /api/a returns the metrics of /api/a/b and /api/a/c too.
    pub fn handle(&self, path: &str, is_listing_request: bool, buckets: Vec<String>) -> V3Answer {
        // Require that metrics path has one component at least.
        if path == "/" {
            return V3Answer::NotFound;
        }
        if is_listing_request {
            return self.list_metrics(path).map_or(V3Answer::NotFound, V3Answer::List);
        }
        let mut unlockers: Vec<Box<dyn FnOnce()>> = Vec::new();
        let mut gatherers: Vec<Arc<prom::Registry>> = Vec::new();
        for collector_path_v in self.metrics_data.collector_paths.iter().filter(|p| p.is_descendant_of(path)) {
            // For Bucket metrics the buckets are set inside the metric group, so that they affect collection. If no
            // buckets are provided, no bucket metrics are returned.
            if let Some(bmg) = self.metrics_data.bucket_mg_map.get(collector_path_v) {
                if buckets.is_empty() {
                    continue;
                }
                unlockers.push(bmg.lock_and_set_buckets(buckets.clone()));
            }
            if let Some(g) = self.metrics_data.mg_gatherers.get(collector_path_v) {
                gatherers.push(g.clone());
            }
        }
        // Collecting runs the (blocking) metric loaders; the buckets stay set until it is done.
        let scrape = (!gatherers.is_empty())
            .then(|| s3lite_rt::blocking(|| prom::encode_text(&prom::merge(gatherers.iter().map(|g| prom::Gather::gather(&**g)).collect()))));
        for unlock in unlockers.into_iter().rev() {
            unlock();
        }
        match scrape {
            Some(Ok(body)) => V3Answer::Scrape(body),
            _ => V3Answer::NotFound,
        }
    }

    /// Serves a request below the metrics v3 path (`pathComps` is what follows it).
    ///
    /// When the `list` query parameter is provided (its value is ignored), the server lists all metrics that could be
    /// returned for the requested path.
    ///
    /// The (repeatable) `buckets` query parameter is a list of bucket names (or it could be a comma separated value) to
    /// return metrics with a bucket label. Bucket metrics will be returned only for the provided buckets. If no buckets
    /// parameter is provided, no bucket metrics are returned.
    pub fn serve(&self, rest_request: &super::rest_kit::RestReq, path_comps: &str) -> Response {
        let mut path_components = path_comps.to_string();
        let mut buckets: Vec<String> = Vec::new();
        if path_components.starts_with("/bucket/") {
            // bucket specific metrics, extract the bucket name from the path: it's the last part of the path, e.g.
            // /bucket/api/<bucket-name>; it is dynamic and hence not part of the collector path.
            let bucket_idx = path_components.rfind('/').unwrap_or(0);
            buckets.push(path_components[bucket_idx + 1..].to_string());
            path_components.truncate(bucket_idx);
        }
        match self.handle(&path_components, rest_request.has_form("list"), buckets) {
            V3Answer::NotFound => (StatusCode::NOT_FOUND, "Metrics Resource Not found
").into_response(),
            V3Answer::Scrape(body) => scrape_reply(body),
            V3Answer::List(metrics) => list_reply(&metrics, rest_request.header("content-type") == "application/json"),
        }
    }
}

fn scrape_reply(body: Vec<u8>) -> Response {
    ([(::http::header::CONTENT_TYPE, METRICS_CONTENT_TYPE)], body).into_response()
}

fn list_reply(metrics: &[MetricDisplay], json: bool) -> Response {
    if json {
        return ([(::http::header::CONTENT_TYPE, "application/json")], serde_json::to_vec(metrics).unwrap_or_default()).into_response();
    }
    // If not JSON, return plain text. We format it as a markdown table for readability.
    let mut b = String::from("| Name | Type | Help | Labels |
| ---- | ---- | ---- | ------ |
");
    b.extend(metrics.iter().map(MetricDisplay::table_row));
    ([(::http::header::CONTENT_TYPE, "text/plain")], b).into_response()
}
