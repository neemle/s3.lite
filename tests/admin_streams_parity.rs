//! Admin stream / peer metrics / healthinfo shapes against the reference binary (DOS-83, found with .check/tls/*: the
//! reference and Rust nodes next to each other, raw wire captures and grid payloads). The fixtures under
//! tests/fixtures/reference_oracle were written by the reference oracle binary (2 node cluster, plain HTTP).
use serde_json::Value;
use s3lite_api::cmd::RealtimeMetrics;
use s3lite_admin_types as admin_types;
use std::collections::BTreeSet;

const METRICS: &str = include_str!("fixtures/reference_oracle/realtime_metrics_all.json");
const SYS: &str = include_str!("fixtures/reference_oracle/healthinfo_sys_reference.json");

/// The metrics call takes these bit values in `types=`: the scanner is bit 0 (a `1 << 1` here once made every
/// `types=` request answer with the wrong collectors).
#[test]
fn metric_type_bits_are_the_reference_values() {
    let all = [
        admin_types::METRICS_SCANNER,
        admin_types::METRICS_DISK,
        admin_types::METRICS_OS,
        admin_types::METRICS_BATCH_JOBS,
        admin_types::METRICS_SITE_RESYNC,
        admin_types::METRIC_NET,
        admin_types::METRICS_MEM,
        admin_types::METRICS_CPU,
        admin_types::METRICS_RPC,
        admin_types::METRICS_RUNTIME,
    ];
    for (i, metric_type) in all.iter().enumerate() {
        assert_eq!(metric_type.0, 1 << i, "metric type #{i}");
    }
    assert_eq!(admin_types::METRICS_ALL.0, 1023);
}

fn canon(value: &Value) -> Value {
    match value {
        Value::Number(n) => serde_json::json!(n.as_f64().unwrap_or(0.0)),
        Value::Array(array) => Value::Array(array.iter().map(canon).collect()),
        Value::Object(object) => Value::Object(object.iter().map(|(k, value)| (k.clone(), canon(value))).collect()),
        object => object.clone(),
    }
}

/// Path and both values of the first difference of two JSON values.
fn first_diff(reference_value: &Value, other_value: &Value, path: &str) -> Option<String> {
    match (reference_value, other_value) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(reference_field), Some(rust_field)) => first_diff(reference_field, rust_field, &format!("{path}.{k}")),
                (reference_field, rust_field) => Some(format!("{path}.{k}: go {reference_field:?} rust {rust_field:?}")),
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (reference_field, rust_field))| first_diff(reference_field, rust_field, &format!("{path}[{i}]")))
        }
        (reference_field, rust_field) if reference_field == rust_field => None,
        (reference_field, rust_field) => Some(format!("{path}: go {reference_field} rust {rust_field}")),
    }
}

/// grid.JSON[realtimeMetrics] / the admin `metrics` stream: the reference's outer `aggregated` and `by_host` shadow
/// the embedded ones, and the keys come in struct order. Rust used to write `aggregated` twice and then fail to read
/// it back ("duplicate field `aggregated`") when a Rust node merged the answer of a Rust peer.
#[test]
fn realtime_metrics_round_trip_a_reference_payload() {
    let metrics: RealtimeMetrics = serde_json::from_str(METRICS).expect("the reference payload decodes");
    let out = serde_json::to_string(&metrics).unwrap();
    assert_eq!(out.matches("\"aggregated\":").count(), 1, "{}", &out[..200.min(out.len())]);
    let pos = |k: &str| out.find(&format!("\"{k}\":")).unwrap_or_else(|| panic!("no {k}"));
    assert!(pos("hosts") < pos("by_disk") && pos("by_disk") < pos("final") && pos("final") < pos("aggregated"));
    assert!(pos("aggregated") < pos("by_host"));
    let reference_parsed: Value = serde_json::from_str(METRICS).unwrap();
    let rust_parsed: Value = serde_json::from_str(&out).unwrap();
    if let Some(test_first_diff) = first_diff(&canon(&reference_parsed), &canon(&rust_parsed), "$") {
        panic!("{}", test_first_diff);
    }
    // a Rust node reads what a Rust node wrote
    let again: RealtimeMetrics = serde_json::from_str(&out).expect("own payload decodes");
    assert_eq!(serde_json::to_string(&again).unwrap(), out);
}

/// The reference sends `null` for nil slices / maps: all of them must decode.
#[test]
fn realtime_metrics_null_members_decode() {
    let metrics: RealtimeMetrics =
        serde_json::from_str(r#"{"errors":null,"hosts":null,"aggregated":{},"by_host":null,"by_disk":null}"#).unwrap();
    assert!(metrics.realtime_metrics.hosts.is_empty() && metrics.by_host.is_empty());
}

/// TraceInfo.http.*.body is a reference []byte: a base64 string, not an array of numbers; header maps are written key
/// sorted.
#[test]
fn trace_info_body_is_base64_and_headers_sorted() {
    let mut trace_info = admin_types::TraceInfo::default();
    let mut header_map = http::HeaderMap::new();
    for k in ["x-zed", "accept-ranges", "etag"] {
        header_map.insert(http::HeaderName::from_static(k), http::HeaderValue::from_static("v"));
    }
    let mut http = admin_types::TraceHTTPStats::default();
    http.resp_info.body = b"<BLOB>".to_vec();
    http.resp_info.headers = header_map;
    trace_info.http = Some(http);
    let json = serde_json::to_string(&trace_info).unwrap();
    assert!(json.contains("\"body\":\"PEJMT0I+\""), "{}", json);
    let (accept_ranges_pos, etag_pos, z) = (json.find("Accept-Ranges").unwrap(), json.find("Etag").unwrap(), json.find("X-Zed").unwrap());
    assert!(accept_ranges_pos < etag_pos && etag_pos < z, "{}", json);
    let back: admin_types::TraceInfo = serde_json::from_str(&json).unwrap();
    assert_eq!(back.http.unwrap().resp_info.body, b"<BLOB>");
}

/// Key paths of a JSON value: objects add `.key`, arrays `[]`.
fn paths(value: &Value, path: &str, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (k, value) in object {
                out.insert(format!("{path}.{k}"));
                paths(value, &format!("{path}.{k}"), out);
            }
        }
        Value::Array(elements) => elements.iter().for_each(|value| paths(value, &format!("{path}[]"), out)),
        _ => {}
    }
}

fn keyset(value: &Value) -> BTreeSet<String> {
    let mut key_set = BTreeSet::new();
    paths(value, "$", &mut key_set);
    key_set
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

fn reference_sys(name: &str) -> Value {
    serde_json::from_str::<Value>(SYS).unwrap()[name][0].clone()
}

/// Keys the reference node wrote that this node must write too, ignoring those the reference leaves out when
/// the value is zero (`omitempty`) and that depend on the machine (a process in the foreground, an
/// ancestor).
fn assert_same_shape(name: &str, rust: Value, optional: &[&str]) {
    let (reference, rs) = (keyset(&reference_sys(name)), keyset(&rust));
    let missing: Vec<_> = reference.difference(&rs).filter(|k| !optional.iter().any(|difference| k.ends_with(difference))).collect();
    let extra: Vec<_> = rs.difference(&reference).filter(|k| !optional.iter().any(|difference| k.ends_with(difference))).collect();
    assert!(missing.is_empty() && extra.is_empty(), "{name}: missing {missing:?} extra {extra:?}");
}

/// admin_types.GetProcInfo: every key of the reference output (gopsutil process structs, mem_maps summed, status as a
/// name).
#[test]
fn healthinfo_procinfo_has_the_reference_shape() {
    let runtime = rt().block_on(admin_types::get_proc_info(&(), "node1:9000"));
    assert_eq!(runtime.node_common.error, "");
    let value = serde_json::to_value(&runtime).unwrap();
    assert!(["running", "sleep"].contains(&value["status"].as_str().unwrap()), "{}", value["status"]);
    let machine_dependent = ["ppid", "children_pids", "is_background", "num_connections", "cpu_percent", "nice"];
    assert_same_shape("procinfo", value, &machine_dependent);
}

#[test]
fn healthinfo_sysconfig_services_errors_have_the_reference_shape() {
    let runtime = rt().block_on(admin_types::get_sys_config(&(), "node1:9000"));
    let json = serde_json::to_string(&runtime).unwrap();
    // keys sorted like the reference's map encoding
    let pos: Vec<_> = ["proc-cmdline", "rlimit-max", "thp-config", "time-info"].iter().map(|k| json.find(k)).collect();
    assert!(pos.iter().all(std::option::Option::is_some) && pos.windows(2).all(|w| w[0] < w[1]), "{}", json);
    let value = serde_json::to_value(&runtime).unwrap();
    assert_eq!(keyset(&value["config"]["time-info"]), keyset(&reference_sys("config")["config"]["time-info"]));
    let sv = rt().block_on(admin_types::get_sys_services(&(), "node1:9000"));
    assert_same_shape("services", serde_json::to_value(&sv).unwrap(), &[]);
    let se = serde_json::to_value(rt().block_on(admin_types::get_sys_errors(&(), "node1:9000"))).unwrap();
    let keys = ["$.addr", "$.errors", "$.errors[]", "$.error"];
    let allowed: BTreeSet<String> = keys.iter().map(std::string::ToString::to_string).collect();
    assert!(keyset(&se).is_subset(&allowed));
}

/// Partition keeps the reference's key order and has `mount_fs_type` (statfs type name) instead of an
/// invented `name`.
#[test]
fn healthinfo_partitions_have_the_reference_shape() {
    let runtime = rt().block_on(admin_types::get_partitions(&(), "node1:9000"));
    assert!(!runtime.partitions.is_empty());
    let value = serde_json::to_value(&runtime).unwrap();
    let mounted = value["partitions"].as_array().unwrap().iter().find(|x| x.get("mountpoint").is_some()).unwrap();
    let got = keyset(mounted);
    for k in ["$.device", "$.major", "$.minor", "$.mountpoint", "$.fs_type", "$.mount_options", "$.mount_fs_type"] {
        assert!(got.contains(k), "{k} in {got:?}");
    }
    assert!(!got.contains("$.name"));
    // the reference order: device, major, minor, [model, revision], mountpoint, fs_type, mount_options, mount_fs_type,
    // space_*
    let mounted_json = serde_json::to_string(mounted).unwrap();
    let order: Vec<_> = ["device", "major", "minor", "mountpoint", "fs_type", "mount_options", "mount_fs_type"]
        .iter()
        .map(|k| mounted_json.find(&format!("\"{k}\"")).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{}", mounted_json);
}

/// NetInfo has `settings` (ethtool rings / channels), not invented mtu / addrs / flags; an interface that cannot be
/// asked reports `Error getting driver info for <if>: <errno>`.
#[test]
fn healthinfo_netinfo_reports_ethtool_errors_like_the_reference() {
    let n = admin_types::get_net_info("node1:9000", "does-not-exist0");
    let err = &n.node_common.error;
    assert!(err.starts_with("Error getting driver info for does-not-exist0: "), "{}", err);
    assert_eq!(n.interface, "does-not-exist0");
    let value = serde_json::to_value(&n).unwrap();
    assert_eq!(keyset(&value), ["$.addr", "$.error", "$.interface"].iter().map(std::string::ToString::to_string).collect());
}

/// DiskMetric / OSMetrics / ScannerMetrics / NetDevLine write the reference's json keys (`last_minute`,
/// `rx_bytes` ...).
#[test]
fn metrics_structs_use_the_reference_json_names() {
    let metrics: RealtimeMetrics = serde_json::from_str(METRICS).unwrap();
    let value = serde_json::to_value(&metrics).unwrap();
    let aggregated = &value["aggregated"];
    assert!(aggregated["disk"].get("last_minute").is_some() && aggregated["disk"].get("LastMinute").is_none());
    assert!(aggregated["os"].get("last_minute").is_some());
    assert!(aggregated["scanner"].get("last_minute").is_some());
    let net = &aggregated["net"]["netstats"];
    for k in ["name", "rx_bytes", "tx_bytes", "rx_fifo", "tx_compressed"] {
        assert!(net.get(k).is_some(), "netstats.{k}");
    }
}


/// The reference appends to a nil slice: an object speedtest result without server results carries
/// `"servers":null`, and a nil `config.KVS` is written as `null` (cache, credentials, heal ... in healthinfo's
/// s3.lite.config).
#[test]
fn reference_nil_slices_are_written_as_null() {
    let stats = admin_types::SpeedTestStats::default();
    assert_eq!(serde_json::to_value(&stats).unwrap()["servers"], Value::Null);
    let back: admin_types::SpeedTestStats = serde_json::from_value(serde_json::to_value(&stats).unwrap()).unwrap();
    assert!(back.servers.is_empty());
    let kvs = s3lite_api::internal::config::KVS::default();
    assert_eq!(serde_json::to_string(&kvs).unwrap(), "null");
    let back: s3lite_api::internal::config::KVS = serde_json::from_str("null").unwrap();
    assert!(back.0.is_empty());
    assert!(s3lite_admin_types::SUB_SYSTEMS.includes("cache") && s3lite_admin_types::SUB_SYSTEMS.includes("credentials"));
}
