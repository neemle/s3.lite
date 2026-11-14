//! PORT OF go-src/cmd/metrics-v3-handler.go (251 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::config;
use crate::internal::mcontext;
use crate::pkg::env;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::prometheus;
use crate::vendor::prometheus::promhttp;

#[derive(Debug, Clone, Default)]
pub struct promLogger {}

impl promLogger {
    pub fn Println(&self, v: &[&dyn std::fmt::Debug]) {
        metricsLogIf(&GlobalContext, Some(&anyhow!("metrics handler error: {:?}", v)), &[]);
    }
}

impl promhttp::Logger for promLogger {
    fn Println(&self, v: &[&dyn std::fmt::Debug]) {
        promLogger::Println(self, v)
    }
}

pub struct metricsV3Server {
    pub registry: Arc<prometheus::Registry>,
    pub opts: promhttp::HandlerOpts,
    pub auth: Arc<dyn Fn(http::Handler) -> http::Handler + Send + Sync>,

    pub metricsData: Arc<metricsV3Collection>,
}

pub static globalMetricsV3CollectorPaths: parking_lot::RwLock<Vec<collectorPath>> = parking_lot::RwLock::new(Vec::new());
pub static globalMetricsV3Once: std::sync::Once = std::sync::Once::new();

pub fn newMetricsV3Server(auth: Arc<dyn Fn(http::Handler) -> http::Handler + Send + Sync>) -> metricsV3Server {
    let registry = Arc::new(prometheus::NewRegistry());
    let metricGroups = Arc::new(newMetricGroups(&registry));
    globalMetricsV3Once.call_once(|| {
        *globalMetricsV3CollectorPaths.write() = metricGroups.collectorPaths.clone();
    });
    metricsV3Server {
        registry: registry.clone(),
        opts: promhttp::HandlerOpts {
            ErrorLog: Arc::new(promLogger {}),
            ErrorHandling: promhttp::ContinueOnError,
            Registry: registry.clone(),
            MaxRequestsInFlight: 2,
            EnableOpenMetrics: env::Get(EnvPrometheusOpenMetrics, config::EnableOff) == config::EnableOn,
            ProcessStartTime: *globalBootTime, ..Default::default()
        },
        auth: auth,
        metricsData: metricGroups,
    }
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
    /// listMetrics - returns a handler that lists all the metrics that could be
    /// returned for the requested path.
    ///
    /// FIXME: It currently only lists `minio_` prefixed metrics.
    pub fn listMetrics(&self, path: &str) -> Option<http::Handler> {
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

        if matchingMG.len() == 0 {
            return None;
        }

        let mut metrics: Vec<metricDisplay> = Vec::new();
        for collectorPathV in &self.metricsData.collectorPaths {
            if let Some(mg) = matchingMG.get(collectorPathV) {
                let mut commonLabels: Vec<String> = Vec::new();
                for (k, _) in &mg.ExtraLabels {
                    commonLabels.push(k.clone());
                }
                for d in &mg.Descriptors {
                    let mut labels = d.VariableLabels.clone();
                    labels.extend(commonLabels.iter().cloned());
                    let metric = metricDisplay {
                        Name: mg.MetricFQN(d.Name.clone()),
                        Help: d.Help.clone(),
                        Type: MetricType_String(d.Type),
                        Labels: labels,
                    };
                    metrics.push(metric);
                }
            }
        }

        Some(http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
            let contentType = r.Header.Get("Content-Type");
            if contentType == "application/json" {
                w.Header().Set("Content-Type", "application/json");
                if let Ok(b) = serde_json::to_vec(&metrics) {
                    let _ = w.Write(&b);
                }
                return;
            }

            // If not JSON, return plain text. We format it as a markdown table for
            // readability.
            w.Header().Set("Content-Type", "text/plain");
            let mut b = String::new();
            b.push_str("| Name | Type | Help | Labels |\n");
            b.push_str("| ---- | ---- | ---- | ------ |\n");
            for metric in &metrics {
                b.push_str(&metric.TableRow());
            }
            let _ = w.Write(b.as_bytes()); // Go ignores the returned error
        }))
    }

    pub fn handle(&self, path: &str, isListingRequest: bool, buckets: Vec<String>) -> http::Handler {
        let notFoundHandler: http::Handler = http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
            let mut w = w;
            http::Error(&mut w, "Metrics Resource Not found", http::StatusNotFound);
        });

        // Require that metrics path has one component at least.
        if path == "/" {
            return notFoundHandler;
        }

        if isListingRequest {
            let handler = self.listMetrics(path);
            return match handler {
                None => notFoundHandler,
                Some(h) => h,
            };
        }

        // In each of the following cases, we check if the collect path is a
        // descendant of `path`, and if so, we add the corresponding gatherer to
        // the list of gatherers. This way, /api/a will return all metrics returned
        // by /api/a/b and /api/a/c (and any other matching descendant collector
        // paths).

        let mut deferred: Vec<Box<dyn FnOnce()>> = Vec::new();
        let mut gatherers: Vec<Arc<dyn prometheus::Gatherer>> = Vec::new();
        for collectorPathV in &self.metricsData.collectorPaths {
            if collectorPathV.isDescendantOf(path) {
                let gatherer = self.metricsData.mgGatherers.get(collectorPathV).cloned();

                // For Bucket metrics we need to set the buckets argument inside the
                // metric group, so that it will affect collection. If no buckets
                // are provided, we will not return bucket metrics.
                if let Some(bmg) = self.metricsData.bucketMGMap.get(collectorPathV) {
                    if buckets.len() == 0 {
                        continue;
                    }
                    let unLocker = bmg.LockAndSetBuckets(buckets.clone());
                    deferred.push(unLocker);
                }
                if let Some(g) = gatherer {
                    gatherers.push(g);
                }
            }
        }

        if gatherers.len() == 0 {
            for d in deferred.into_iter().rev() {
                d();
            }
            return notFoundHandler;
        }

        let res = promhttp::HandlerFor(prometheus::Gatherers(gatherers), self.opts.clone());
        for d in deferred.into_iter().rev() {
            d();
        }
        res
    }

    /// ServeHTTP - implements http.Handler interface.
    ///
    /// When the `list` query parameter is provided (its value is ignored), the
    /// server lists all metrics that could be returned for the requested path.
    ///
    /// The (repeatable) `buckets` query parameter is a list of bucket names (or it
    /// could be a comma separated value) to return metrics with a bucket label.
    /// Bucket metrics will be returned only for the provided buckets. If no buckets
    /// parameter is provided, no bucket metrics are returned.
    pub fn ServeHTTP(&self, w: http::ResponseWriterHandle, r: http::Request) {
        let mut pathComponents = mux::Vars(&r).get("pathComps").cloned().unwrap_or_default();
        let isListingRequest = r.Form.Has("list");

        let mut buckets: Vec<String> = Vec::new();
        if pathComponents.starts_with("/bucket/") {
            // bucket specific metrics, extract the bucket name from the path.
            // it's the last part of the path. e.g. /bucket/api/<bucket-name>
            let bucketIdx = pathComponents.rfind("/").map(|i| i as isize).unwrap_or(-1);
            buckets.push(pathComponents[(bucketIdx + 1) as usize..].to_string());
            // remove bucket from pathComponents as it is dynamic and
            // hence not included in the collector path.
            pathComponents = pathComponents[..bucketIdx as usize].to_string();
        }

        let innerHandler = self.handle(&pathComponents, isListingRequest, buckets);

        // Add tracing to the prom. handler
        let tracedHandler: http::Handler = http::HandlerFunc::new(move |w: http::ResponseWriterHandle, r: http::Request| {
            if let Some(tc) = getTraceCtxt(&r.Context()) {
                tc.SetFuncName("handler.MetricsV3");
                if tc.ResponseRecorder.is_some() {
                    tc.SetLogErrBody();
                }
            }

            innerHandler.ServeHTTP(w, r);
        });

        // Add authentication
        (self.auth)(tracedHandler).ServeHTTP(w, r);
    }
}
