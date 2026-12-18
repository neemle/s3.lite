//! The calls that heal, ask the key service, measure and watch the two nodes.
use crate::admin::{Node, json_of, lines_of};
use serde_json::Value;

pub async fn healing(node: &Node<'_>) {
    let options = "{\"recursive\":true,\"dryRun\":false}";
    let started = node.done("POST", "/heal/photos", options).await;
    assert!(started.contains("clientToken"), "{started}");
    let forced = node.done("POST", "/heal/photos?forceStart=true", options).await;
    let forced = json_of(&forced);
    let stopped = node.done("POST", "/heal/photos?forceStop=true", options).await;
    let stopped = json_of(&stopped);
    assert!(forced["clientToken"].is_string(), "{forced}");
    assert_eq!(stopped["clientToken"], forced["clientToken"], "{stopped}");
}

/// The key service of the server, which has one static key.
pub async fn keys(node: &Node<'_>) {
    let status = json_of(&node.done("GET", "/kms/status", "").await);
    assert_eq!(status["default-key-id"], "test-key", "{status}");
    let version = json_of(&node.done("GET", "/kms/version", "").await);
    assert_eq!(version["version"], "v1", "{version}");
    let key = json_of(&node.done("GET", "/kms/keys/test-key/status", "").await);
    assert_eq!(key["key-id"], "test-key", "{key}");
    counted_keys(node).await;
    unsupported_keys(node).await;
}

/// The requests to the key service are counted and its one key is listed.
async fn counted_keys(node: &Node<'_>) {
    let metrics = json_of(&node.done("GET", "/kms/metrics", "").await);
    assert!(metrics["kms_req_success"].as_u64() > Some(0), "{metrics}");
    assert_eq!(metrics["kms_req_failure"], 0, "{metrics}");
    let listed = json_of(&node.done("GET", "/kms/keys?pattern=*", "").await);
    assert_eq!(listed[0]["name"], "test-key", "{listed}");
}

/// A static key lists no APIs of a key service and makes no keys.
async fn unsupported_keys(node: &Node<'_>) {
    for (method, target) in [("GET", "/kms/apis"), ("POST", "/kms/keys/another-key")] {
        let (code, text) = node.call(method, target, "").await;
        assert_eq!(code, 500, "{target}: {text}");
        assert!(text.contains("functionality is not supported"), "{text}");
    }
}

pub async fn speed(node: &Node<'_>) {
    drives(node).await;
    network(node).await;
    for target in [
        "/speedtest/object?size=4096&concurrent=2&duration=1s",
        "/speedtest/object?size=4096&concurrent=2&duration=1s&autotune=true",
    ] {
        objects(node, target).await;
    }
    // only replicating sites have a speed test between sites
    let (code, text) = node.call("POST", "/speedtest/site", "").await;
    assert_eq!(code, 501, "{text}");
    assert!(text.contains("not implemented"), "{text}");
}

async fn drives(node: &Node<'_>) {
    let target = "/speedtest/drive?blocksize=4096&filesize=8192";
    let reports = lines_of(&node.finished("POST", target).await);
    let measured: Vec<_> = reports
        .iter()
        .filter_map(|report| report["drivePerf"].as_array())
        .flatten()
        .collect();
    assert_eq!(measured.len(), 4, "{reports:?}");
    let works = |drive: &&Value| drive["writeThroughput"].as_u64() > Some(0);
    assert!(measured.iter().all(works), "{reports:?}");
}

async fn network(node: &Node<'_>) {
    let report = json_of(&node.finished("POST", "/speedtest/net?duration=1s").await);
    let nodes = report["nodeResults"].as_array().expect("the results");
    assert_eq!(nodes.len(), 2, "{report}");
    let sent = |result: &Value| result["tx"].as_u64() > Some(0);
    assert!(nodes.iter().all(sent), "{report}");
}

async fn objects(node: &Node<'_>, target: &str) {
    let reports = lines_of(&node.finished("POST", target).await);
    let last = reports.last().expect("a result");
    assert_eq!(last["servers"], 2, "{last}");
    assert_eq!(last["size"], 4096, "{last}");
}

pub async fn streams(node: &Node<'_>, peer: &str) {
    let trace = "/trace?s3=true&internal=true&storage=true&os=true&bootstrap=true";
    let booted = |seen: &str| seen.contains("\"funcname\":\"BOOTSTRAP\"");
    node.followed(trace, booted).await;
    logs(node).await;
    host_metrics(node).await;
    health(node, peer).await;
}

/// The log stream sends the entries the node holds, then blanks that keep it open. A healthy node may hold none.
async fn logs(node: &Node<'_>) {
    let kept_alive = |seen: &str| seen.ends_with(' ');
    let seen = node.followed("/log?limit=20&logType=all", kept_alive).await;
    for entry in lines_of(&seen) {
        assert!(entry["level"].is_string(), "{entry}");
        assert!(entry["api"]["name"].is_string(), "{entry}");
    }
}

async fn host_metrics(node: &Node<'_>) {
    let target = "/metrics?n=2&interval=1s&by-disk=true&by-host=true";
    let samples = lines_of(&node.finished("GET", target).await);
    let last = samples.last().expect("a sample");
    assert_eq!(last["hosts"].as_array().map(Vec::len), Some(2), "{last}");
    let disks = last["by_disk"].as_object().map(serde_json::Map::len);
    assert_eq!(disks, Some(4), "{last}");
}

/// Every section of the health report, with the addresses of the deployment replaced.
async fn health(node: &Node<'_>, peer: &str) {
    let sections = "syscpu=true&sysdrivehw=true&sysmem=true&sysosinfo=true&sysprocess=true&sysnet=true\
        &syserrors=true&sysservices=true&sysconfig=true&s3liteinfo=true&s3liteconfig=true";
    let target = format!("/health-info?{sections}&anonymize=strict&deadline=60s");
    let text = node.finished("GET", &target).await;
    let report = lines_of(&text);
    for line in &report {
        let rest = without_counters(line.clone()).to_string();
        assert!(!rest.contains(peer), "{}", around(&rest, peer));
    }
    let last = report.last().expect("a report");
    assert_eq!(last["version"], "3", "{last}");
    for section in ["cpus", "meminfo", "osinfo", "services", "config"] {
        let nodes = last["sys"][section].as_array().map(Vec::len);
        assert_eq!(nodes, Some(2), "{section}: {last}");
    }
    anonymized(&last["s3lite"]["info"]["servers"], node.address);
}

/// The value with only the named hosts of its live metrics: the counters below them carry the addresses of the
/// nodes, which the anonymization leaves as they are (as the original server does).
fn without_counters(value: Value) -> Value {
    match value {
        Value::Object(mut members) => {
            if members.remove("aggregated").is_some() {
                let hosts = members.get("by_host").and_then(Value::as_object);
                let named: Vec<String> = hosts.into_iter().flatten().map(|(host, _)| host.clone()).collect();
                members.insert("by_host".to_string(), named.into());
            }
            let kept = members.into_iter();
            Value::Object(kept.map(|(name, member)| (name, without_counters(member))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(without_counters).collect()),
        other => other,
    }
}

/// The text on both sides of the first place of the words.
fn around(text: &str, words: &str) -> String {
    let at = text.find(words).unwrap_or_default();
    let from = at.saturating_sub(300);
    let to = text.len().min(at + 100);
    String::from_utf8_lossy(&text.as_bytes()[from..to]).into_owned()
}

/// Both servers, each named by a replaced endpoint, and the address of the asked node nowhere in them.
fn anonymized(servers: &Value, address: &str) {
    let listed = servers.as_array().expect("the servers");
    let mut names: Vec<&str> = listed.iter().filter_map(|server| server["endpoint"].as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!((listed.len(), names.len()), (2, 2), "{servers}");
    assert!(names.iter().all(|name| name.starts_with("pool1.server")), "{servers}");
    assert!(!servers.to_string().contains(address), "{servers}");
}
