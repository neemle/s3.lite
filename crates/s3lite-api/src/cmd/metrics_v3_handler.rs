//! PORT OF go-src/cmd/metrics-v3-handler.go (251 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::config;
use crate::internal::mcontext;
use crate::pkg::env;
use axum::response::{IntoResponse, Response};
use ::http::StatusCode;
use s3lite_promkit as prom;

pub struct metricsV3Server {
    pub metricsData: Arc<metricsV3Collection>,
}

pub fn newMetricsV3Server(app: &'static AppState) -> metricsV3Server {
    let metricGroups = Arc::new(newMetricGroups(app));
    metricsV3Server { metricsData: metricGroups }
}

/// What a metrics v3 request asks for.
pub enum V3Answer {
    NotFound,
    /// The list of the metrics a path would return.
    List(Vec<metricDisplay>),
    /// The Prometheus text exposition of the matching metric groups.
    Scrape(Vec<u8>),
}

/// metricDisplay - contains info on a metric for display purposes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct metricDisplay {
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "help")]
    pub Help: String,
    #[serde(rename = "type")]
    pub Type: String,
    #[serde(rename = "labels")]
    pub Labels: Vec<String>,
}

impl metricDisplay {
    pub fn String(&self) -> String {
        format!("Name: {}\nType: {}\nHelp: {}\nLabels: {{{}}}\n", self.Name, self.Type, self.Help, self.Labels.join(","))
    }

    pub fn TableRow(&self) -> String {
        let mut labels = self.Labels.join(",");
        if labels == "" {
            labels = "".to_string();
        } else {
            labels = "`".to_string() + &labels + "`";
        }
        format!("| `{}` | `{}` | {} | {} |\n", self.Name, self.Type, self.Help, labels)
    }
}

impl metricsV3Server {
    /// listMetrics - lists all the metrics that could be returned for the requested path.
    ///
    /// FIXME: It currently only lists `srv_` prefixed metrics.
    pub fn listMetrics(&self, path: &str) -> Option<Vec<metricDisplay>> {
        // First collect all matching MetricsGroup's
        let mut matchingMG: HashMap<collectorPath, Arc<MetricsGroup>> = HashMap::new();
        for collPath in &self.metricsData.collectorPaths {
            if collPath.isDescendantOf(path) {
                if let Some(v) = self.metricsData.mgMap.get(collPath) {
                    matchingMG.insert(*collPath, v.clone());
                } else if let Some(v) = self.metricsData.bucketMGMap.get(collPath) {
                    matchingMG.insert(*collPath, v.clone());
                }
            }
        }
        if matchingMG.is_empty() {
            return None;
        }
        let mut metrics: Vec<metricDisplay> = Vec::new();
        for collectorPathV in &self.metricsData.collectorPaths {
            let Some(mg) = matchingMG.get(collectorPathV) else { continue };
            let commonLabels: Vec<String> = mg.ExtraLabels.keys().cloned().collect();
            for d in &mg.Descriptors {
                let mut labels = d.VariableLabels.clone();
                labels.extend(commonLabels.iter().cloned());
                metrics.push(metricDisplay { Name: mg.MetricFQN(d.Name.clone()), Help: d.Help.clone(), Type: MetricType_String(d.Type), Labels: labels });
            }
        }
        Some(metrics)
    }

    /// The answer for a path: all metrics of the collector paths below it. Every group whose collector path is a
    /// descendant of `path` is gathered, so /api/a returns the metrics of /api/a/b and /api/a/c too.
    pub fn handle(&self, path: &str, isListingRequest: bool, buckets: Vec<String>) -> V3Answer {
        // Require that metrics path has one component at least.
        if path == "/" {
            return V3Answer::NotFound;
        }
        if isListingRequest {
            return self.listMetrics(path).map_or(V3Answer::NotFound, V3Answer::List);
        }
        let mut unlockers: Vec<Box<dyn FnOnce()>> = Vec::new();
        let mut gatherers: Vec<Arc<prom::Registry>> = Vec::new();
        for collectorPathV in self.metricsData.collectorPaths.iter().filter(|p| p.isDescendantOf(path)) {
            // For Bucket metrics the buckets are set inside the metric group, so that they affect collection. If no
            // buckets are provided, no bucket metrics are returned.
            if let Some(bmg) = self.metricsData.bucketMGMap.get(collectorPathV) {
                if buckets.is_empty() {
                    continue;
                }
                unlockers.push(bmg.LockAndSetBuckets(buckets.clone()));
            }
            if let Some(g) = self.metricsData.mgGatherers.get(collectorPathV) {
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
    pub fn serve(&self, r: &super::rest_kit::RestReq, pathComps: &str) -> Response {
        let mut pathComponents = pathComps.to_string();
        let mut buckets: Vec<String> = Vec::new();
        if pathComponents.starts_with("/bucket/") {
            // bucket specific metrics, extract the bucket name from the path: it's the last part of the path, e.g.
            // /bucket/api/<bucket-name>; it is dynamic and hence not part of the collector path.
            let bucketIdx = pathComponents.rfind('/').unwrap_or(0);
            buckets.push(pathComponents[bucketIdx + 1..].to_string());
            pathComponents.truncate(bucketIdx);
        }
        match self.handle(&pathComponents, r.has_form("list"), buckets) {
            V3Answer::NotFound => (StatusCode::NOT_FOUND, "Metrics Resource Not found
").into_response(),
            V3Answer::Scrape(body) => scrape_reply(body),
            V3Answer::List(metrics) => list_reply(&metrics, r.header("content-type") == "application/json"),
        }
    }
}

fn scrape_reply(body: Vec<u8>) -> Response {
    ([(::http::header::CONTENT_TYPE, metricsContentType)], body).into_response()
}

fn list_reply(metrics: &[metricDisplay], json: bool) -> Response {
    if json {
        return ([(::http::header::CONTENT_TYPE, "application/json")], serde_json::to_vec(metrics).unwrap_or_default()).into_response();
    }
    // If not JSON, return plain text. We format it as a markdown table for readability.
    let mut b = String::from("| Name | Type | Help | Labels |
| ---- | ---- | ---- | ------ |
");
    b.extend(metrics.iter().map(metricDisplay::TableRow));
    ([(::http::header::CONTENT_TYPE, "text/plain")], b).into_response()
}
