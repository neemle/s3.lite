//! What the metrics tests share: the running node, the scrape entry points of the router, and a reader of the Prometheus
//! text exposition they answer with.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use s3lite_promkit as prom;
use s3lite_services::admin_types;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::AuthPorts;
use s3lite_metacache::host::MetacacheHost;
use s3lite_metrics::{MetricsV3Collection, new_metric_groups};
use s3lite_metrics::metrics_resource::metrics_resource_handler;
use s3lite_metrics::metrics_v2::{
    ScrapeSource, init_metrics_v2, metrics_bucket_handler, metrics_node_handler,
    metrics_server_handler,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_service_core::cmd::{AppState, buckets};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::http::ResponseStats;
pub use s3lite_testkit::services_server::TestServer;
use std::collections::BTreeMap;
use std::time::Duration;

/// One sample of an exposition.
#[derive(Debug, Clone)]
pub struct Series {
    pub name: String,
    pub labels: BTreeMap<String, String>,
    pub value: f64,
}

/// The parsed text exposition of a scrape.
pub struct Exposition {
    pub text: String,
    pub series: Vec<Series>,
}

fn parse_labels(block: &str) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    let mut characters = block.chars().peekable();
    while characters.peek().is_some() {
        let name: String = characters.by_ref().take_while(|character| *character != '=').collect();
        assert_eq!(characters.next(), Some('"'), "a label value opens with a quote in {block}");
        let mut value = String::new();
        while let Some(character) = characters.next() {
            match character {
                '"' => break,
                '\\' => match characters.next() {
                    Some('n') => value.push('\n'),
                    Some(escaped) => value.push(escaped),
                    None => panic!("a dangling escape in {block}"),
                },
                other => value.push(other),
            }
        }
        labels.insert(name.trim_start_matches(',').to_string(), value);
        if characters.peek() == Some(&',') {
            characters.next();
        }
    }
    labels
}

fn parse_series(line: &str) -> Series {
    let (head, value) = line.rsplit_once(' ').unwrap_or_else(|| panic!("a sample line has a value: {line}"));
    let value = match value {
        "+Inf" => f64::INFINITY,
        "-Inf" => f64::NEG_INFINITY,
        text => text.parse().unwrap_or_else(|_| panic!("a numeric sample value in {line}")),
    };
    match head.split_once('{') {
        Some((name, rest)) => Series { name: name.to_string(), labels: parse_labels(rest.trim_end_matches('}')), value },
        None => Series { name: head.to_string(), labels: BTreeMap::new(), value },
    }
}

impl Exposition {
    pub fn parse(body: &[u8]) -> Exposition {
        let text = String::from_utf8(body.to_vec()).expect("the exposition is UTF-8");
        let series = text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).map(parse_series).collect();
        Exposition { text, series }
    }

    /// The samples of a metric.
    pub fn of(&self, name: &str) -> Vec<&Series> {
        self.series.iter().filter(|series| series.name == name).collect()
    }

    /// The sample of a metric that carries the given labels.
    pub fn find(&self, name: &str, labels: &[(&str, &str)]) -> Option<&Series> {
        self.series.iter().find(|series| series.name == name && labels.iter().all(|(label, value)| series.labels.get(*label).map(String::as_str) == Some(*value)))
    }

    /// The value of the sample of a metric that carries the given labels.
    pub fn value(&self, name: &str, labels: &[(&str, &str)]) -> f64 {
        self.find(name, labels).unwrap_or_else(|| panic!("no sample {name}{labels:?} in:\n{}", self.text)).value
    }

    pub fn has(&self, name: &str) -> bool {
        self.series.iter().any(|series| series.name == name)
    }

    /// The `# HELP` text of a metric.
    pub fn help(&self, name: &str) -> Option<&str> {
        self.text.lines().find_map(|line| line.strip_prefix(&format!("# HELP {name} ")))
    }

    /// The `# TYPE` of a metric.
    pub fn kind(&self, name: &str) -> Option<&str> {
        self.text.lines().find_map(|line| line.strip_prefix(&format!("# TYPE {name} ")))
    }
}

/// The exposition a v2 scrape source answers with.
pub async fn scrape_source(source: ScrapeSource) -> Exposition {
    Exposition::parse(&source.scrape().await.expect("the scrape is served"))
}

/// The name of the node the tests run: the value of the `server` label.
pub const NODE_NAME: &str = "127.0.0.1:9000";

/// A running node of four temporary drives.
pub async fn node(tag: &str) -> TestServer {
    let _starting = crate::fake_target::starting().await;
    named(TestServer::start(tag).await)
}

/// The node under the name the tests know it by.
pub fn named(server: TestServer) -> TestServer {
    *server.app.cells.rt.local_node_name.write() = NODE_NAME.to_string();
    *server.app.cells.rt.srv_addr.write() = NODE_NAME.to_string();
    server
}

/// The v3 metric groups of a node, scraped like the v3 handler does: the groups below a path are gathered, the
/// bucket groups only when buckets are named.
pub struct V3Scrape {
    pub collection: MetricsV3Collection,
}

impl V3Scrape {
    pub fn of(server: &TestServer) -> V3Scrape {
        V3Scrape::of_app(server.app)
    }

    pub fn of_app(app: &'static AppState) -> V3Scrape {
        V3Scrape { collection: new_metric_groups(app) }
    }

    /// The exposition of the metrics below `path`, none when no group matches.
    pub fn scrape(&self, path: &str, buckets: &[&str]) -> Option<Exposition> {
        let mut unlockers: Vec<Box<dyn FnOnce()>> = Vec::new();
        let mut gatherers = Vec::new();
        for collector_path in self.collection.collector_paths.iter().filter(|collector_path| collector_path.is_descendant_of(path)) {
            let bucket_group = self.collection.bucket_mg_map.get(collector_path);
            if bucket_group.is_some() && buckets.is_empty() {
                continue;
            }
            unlockers.extend(bucket_group.map(|group| group.lock_and_set_buckets(buckets.iter().map(ToString::to_string).collect())));
            gatherers.extend(self.collection.mg_gatherers.get(collector_path).cloned());
        }
        let body = (!gatherers.is_empty()).then(|| prom::encode_text(&prom::merge(gatherers.iter().map(|gatherer| prom::Gather::gather(&**gatherer)).collect())));
        for unlock in unlockers.into_iter().rev() {
            unlock();
        }
        Some(Exposition::parse(&body?.expect("the exposition encodes")))
    }
}

/// The statistics of a finished request that answered with `status` after `milliseconds`.
pub fn answered(status: u16, milliseconds: u64) -> ResponseStats {
    ResponseStats::new(status, Duration::from_millis(milliseconds))
}

/// What the scanner found on the drives, stored the way the scanner stores it: the node reports it as the usage of the
/// cluster from then on.
pub async fn scan_usage(server: &TestServer) -> DataUsageInfo {
    let objects = server.objects();
    let (updates, mut results) = tokio::sync::mpsc::channel(1);
    let scanning = tokio::spawn({
        let objects = objects.clone();
        async move { objects.ns_scanner(&Ctx::background(), updates, 0, admin_types::HEAL_NORMAL_SCAN).await }
    });
    let mut latest = None;
    while let Some(usage) = results.recv().await {
        latest = Some(usage);
    }
    scanning.await.expect("the scan task ends").expect("the scan succeeds");
    let usage = latest.expect("the scan reports its result");
    store_usage(server, &usage).await;
    usage
}

/// The usage the scanner left behind: what the node reports as the usage of the cluster.
pub async fn store_usage(server: &TestServer, usage: &DataUsageInfo) {
    let options = ObjectOptions { max_parity: true, ..Default::default() };
    server.put_object_with(server.objects().sys_dirs().meta(), "buckets/.usage.json", &serde_json::to_vec(usage).expect("usage encodes"), options).await;
}

/// A usage file that is not the scanner's: what the node makes of an unreadable usage.
pub async fn store_raw_usage(server: &TestServer, content: &[u8]) {
    let options = ObjectOptions { max_parity: true, ..Default::default() };
    server.put_object_with(server.objects().sys_dirs().meta(), "buckets/.usage.json", content, options).await;
}

/// Fresh v2 collectors: the groups read what the node holds now instead of what their caches kept.
pub fn refresh(server: &TestServer) {
    init_metrics_v2(server.app);
}

pub async fn cluster(server: &TestServer) -> Exposition {
    scrape_source(metrics_server_handler(&server.app.tele)).await
}

pub async fn node_scrape(server: &TestServer) -> Exposition {
    scrape_source(metrics_node_handler(&server.app.tele)).await
}

pub async fn bucket_scrape(server: &TestServer) -> Exposition {
    scrape_source(metrics_bucket_handler(&server.app.tele)).await
}

pub async fn resource_scrape(server: &TestServer) -> Exposition {
    scrape_source(metrics_resource_handler(&server.app.tele)).await
}

/// The drive paths a metric reports, sorted.
pub fn drives_of(exposition: &Exposition, name: &str, label: &str) -> Vec<String> {
    let mut drives: Vec<String> = exposition.of(name).iter().map(|series| series.labels[label].clone()).collect();
    drives.sort();
    drives
}
