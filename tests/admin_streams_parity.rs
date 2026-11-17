//! Admin stream / peer metrics / healthinfo shapes against the Go binary (DOS-83, found with
//! .check/tls/*: Go and Rust nodes next to each other, raw wire captures and grid payloads).
//! The fixtures under tests/fixtures/go_oracle were written by the Go oracle binary (2 node cluster, plain HTTP).
use serde_json::Value;
use s3lite_api::cmd::realtimeMetrics;
use s3lite_madmin as madmin;
use std::collections::BTreeSet;

const METRICS: &str = include_str!("fixtures/go_oracle/realtime_metrics_all.json");
const SYS: &str = include_str!("fixtures/go_oracle/healthinfo_sys_go.json");

/// `mc admin scanner status` / `mc admin top` / healthinfo send these bit values in `types=`: madmin-go declares
/// `MetricsScanner MetricType = 1 << iota` in a block of its own, so the scanner is bit 0 (a `1 << 1` here once made
/// every `types=` request answer with the wrong collectors).
#[test]
fn metric_type_bits_are_the_go_values() {
    let all = [
        madmin::MetricsScanner,
        madmin::MetricsDisk,
        madmin::MetricsOS,
        madmin::MetricsBatchJobs,
        madmin::MetricsSiteResync,
        madmin::MetricNet,
        madmin::MetricsMem,
        madmin::MetricsCPU,
        madmin::MetricsRPC,
        madmin::MetricsRuntime,
    ];
    for (i, t) in all.iter().enumerate() {
        assert_eq!(t.0, 1 << i, "metric type #{}", i);
    }
    assert_eq!(madmin::MetricsAll.0, 1023);
}

fn canon(v: &Value) -> Value {
    match v {
        Value::Number(n) => serde_json::json!(n.as_f64().unwrap_or(0.0)),
        Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), canon(v))).collect()),
        o => o.clone(),
    }
}

/// Path and both values of the first difference of two JSON values.
fn first_diff(a: &Value, b: &Value, p: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(l), Some(r)) => first_diff(l, r, &format!("{}.{}", p, k)),
                (l, r) => Some(format!("{}.{}: go {:?} rust {:?}", p, k, l, r)),
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (l, r))| first_diff(l, r, &format!("{}[{}]", p, i)))
        }
        (l, r) if l == r => None,
        (l, r) => Some(format!("{}: go {} rust {}", p, l, r)),
    }
}

/// grid.JSON[realtimeMetrics] / the admin `metrics` stream: Go's outer `aggregated` and `by_host` shadow the embedded
/// ones, and the keys come in struct order. Rust used to write `aggregated` twice and then fail to read it back
/// ("duplicate field `aggregated`") when a Rust node merged the answer of a Rust peer.
#[test]
fn realtime_metrics_round_trip_a_go_payload() {
    let m: realtimeMetrics = serde_json::from_str(METRICS).expect("Go payload decodes");
    let out = serde_json::to_string(&m).unwrap();
    assert_eq!(out.matches("\"aggregated\":").count(), 1, "{}", &out[..200.min(out.len())]);
    let pos = |k: &str| out.find(&format!("\"{}\":", k)).unwrap_or_else(|| panic!("no {}", k));
    assert!(pos("hosts") < pos("by_disk") && pos("by_disk") < pos("final") && pos("final") < pos("aggregated"));
    assert!(pos("aggregated") < pos("by_host"));
    let a: Value = serde_json::from_str(METRICS).unwrap();
    let b: Value = serde_json::from_str(&out).unwrap();
    if let Some(d) = first_diff(&canon(&a), &canon(&b), "$") {
        panic!("{}", d);
    }
    // a Rust node reads what a Rust node wrote
    let again: realtimeMetrics = serde_json::from_str(&out).expect("own payload decodes");
    assert_eq!(serde_json::to_string(&again).unwrap(), out);
}

/// Go sends `null` for nil slices / maps: all of them must decode.
#[test]
fn realtime_metrics_null_members_decode() {
    let m: realtimeMetrics =
        serde_json::from_str(r#"{"errors":null,"hosts":null,"aggregated":{},"by_host":null,"by_disk":null}"#).unwrap();
    assert!(m.RealtimeMetrics.Hosts.is_empty() && m.ByHost.is_empty());
}

/// TraceInfo.http.*.body is a Go []byte: a base64 string, not an array of numbers; header maps are written key sorted.
#[test]
fn trace_info_body_is_base64_and_headers_sorted() {
    let mut t = madmin::TraceInfo::default();
    let mut h = s3lite_api::vendor::net_http::Header::default();
    for k in ["X-Zed", "Accept-Ranges", "ETag"] {
        h.0.insert(k.to_string(), vec!["v".to_string()]);
    }
    let mut http = madmin::TraceHTTPStats::default();
    http.RespInfo.Body = b"<BLOB>".to_vec();
    http.RespInfo.Headers = h;
    t.HTTP = Some(http);
    let s = serde_json::to_string(&t).unwrap();
    assert!(s.contains("\"body\":\"PEJMT0I+\""), "{}", s);
    let (a, e, z) = (s.find("Accept-Ranges").unwrap(), s.find("ETag").unwrap(), s.find("X-Zed").unwrap());
    assert!(a < e && e < z, "{}", s);
    let back: madmin::TraceInfo = serde_json::from_str(&s).unwrap();
    assert_eq!(back.HTTP.unwrap().RespInfo.Body, b"<BLOB>");
}

/// Key paths of a JSON value: objects add `.key`, arrays `[]`.
fn paths(v: &Value, p: &str, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                out.insert(format!("{}.{}", p, k));
                paths(v, &format!("{}.{}", p, k), out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| paths(v, &format!("{}[]", p), out)),
        _ => {}
    }
}

fn keyset(v: &Value) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    paths(v, "$", &mut s);
    s
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

fn go_sys(name: &str) -> Value {
    serde_json::from_str::<Value>(SYS).unwrap()[name][0].clone()
}

/// Keys the Go node wrote that this node must write too, ignoring those Go leaves out when the value is zero
/// (`omitempty`) and that depend on the machine (a process in the foreground, an ancestor).
fn assert_same_shape(name: &str, rust: Value, optional: &[&str]) {
    let (go, rs) = (keyset(&go_sys(name)), keyset(&rust));
    let missing: Vec<_> = go.difference(&rs).filter(|k| !optional.iter().any(|o| k.ends_with(o))).collect();
    let extra: Vec<_> = rs.difference(&go).filter(|k| !optional.iter().any(|o| k.ends_with(o))).collect();
    assert!(missing.is_empty() && extra.is_empty(), "{}: missing {:?} extra {:?}", name, missing, extra);
}

/// madmin.GetProcInfo: every key of the Go output (gopsutil process structs, mem_maps summed, status as a name).
#[test]
fn healthinfo_procinfo_has_the_go_shape() {
    let p = rt().block_on(madmin::GetProcInfo(&(), "node1:9000"));
    assert_eq!(p.NodeCommon.Error, "");
    let v = serde_json::to_value(&p).unwrap();
    assert!(["running", "sleep"].contains(&v["status"].as_str().unwrap()), "{}", v["status"]);
    let machine_dependent = ["ppid", "children_pids", "is_background", "num_connections", "cpu_percent", "nice"];
    assert_same_shape("procinfo", v, &machine_dependent);
}

#[test]
fn healthinfo_sysconfig_services_errors_have_the_go_shape() {
    let c = rt().block_on(madmin::GetSysConfig(&(), "node1:9000"));
    let s = serde_json::to_string(&c).unwrap();
    // keys sorted like Go's map encoding
    let pos: Vec<_> = ["proc-cmdline", "rlimit-max", "thp-config", "time-info"].iter().map(|k| s.find(k)).collect();
    assert!(pos.iter().all(std::option::Option::is_some) && pos.windows(2).all(|w| w[0] < w[1]), "{}", s);
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(keyset(&v["config"]["time-info"]), keyset(&go_sys("config")["config"]["time-info"]));
    let sv = rt().block_on(madmin::GetSysServices(&(), "node1:9000"));
    assert_same_shape("services", serde_json::to_value(&sv).unwrap(), &[]);
    let se = serde_json::to_value(rt().block_on(madmin::GetSysErrors(&(), "node1:9000"))).unwrap();
    let keys = ["$.addr", "$.errors", "$.errors[]", "$.error"];
    let allowed: BTreeSet<String> = keys.iter().map(std::string::ToString::to_string).collect();
    assert!(keyset(&se).is_subset(&allowed));
}

/// Partition keeps Go's key order and has `mount_fs_type` (statfs type name) instead of an invented `name`.
#[test]
fn healthinfo_partitions_have_the_go_shape() {
    let p = rt().block_on(madmin::GetPartitions(&(), "node1:9000"));
    assert!(!p.Partitions.is_empty());
    let v = serde_json::to_value(&p).unwrap();
    let mounted = v["partitions"].as_array().unwrap().iter().find(|x| x.get("mountpoint").is_some()).unwrap();
    let got = keyset(mounted);
    for k in ["$.device", "$.major", "$.minor", "$.mountpoint", "$.fs_type", "$.mount_options", "$.mount_fs_type"] {
        assert!(got.contains(k), "{} in {:?}", k, got);
    }
    assert!(!got.contains("$.name"));
    // the Go order: device, major, minor, [model, revision], mountpoint, fs_type, mount_options, mount_fs_type, space_*
    let s = serde_json::to_string(mounted).unwrap();
    let order: Vec<_> = ["device", "major", "minor", "mountpoint", "fs_type", "mount_options", "mount_fs_type"]
        .iter()
        .map(|k| s.find(&format!("\"{}\"", k)).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{}", s);
}

/// NetInfo has `settings` (ethtool rings / channels), not invented mtu / addrs / flags; an interface that cannot be
/// asked reports Go's `Error getting driver info for <if>: <errno>`.
#[test]
fn healthinfo_netinfo_reports_ethtool_errors_like_go() {
    let n = madmin::GetNetInfo("node1:9000", "does-not-exist0");
    let err = &n.NodeCommon.Error;
    assert!(err.starts_with("Error getting driver info for does-not-exist0: "), "{}", err);
    assert_eq!(n.Interface, "does-not-exist0");
    let v = serde_json::to_value(&n).unwrap();
    assert_eq!(keyset(&v), ["$.addr", "$.error", "$.interface"].iter().map(std::string::ToString::to_string).collect());
}

/// DiskMetric / OSMetrics / ScannerMetrics / NetDevLine write Go's json keys (`last_minute`, `rx_bytes` ...).
#[test]
fn metrics_structs_use_the_go_json_names() {
    let m: realtimeMetrics = serde_json::from_str(METRICS).unwrap();
    let v = serde_json::to_value(&m).unwrap();
    let a = &v["aggregated"];
    assert!(a["disk"].get("last_minute").is_some() && a["disk"].get("LastMinute").is_none());
    assert!(a["os"].get("last_minute").is_some());
    assert!(a["scanner"].get("last_minute").is_some());
    let net = &a["net"]["netstats"];
    for k in ["name", "rx_bytes", "tx_bytes", "rx_fifo", "tx_compressed"] {
        assert!(net.get(k).is_some(), "netstats.{}", k);
    }
}

/// madmin.ServerHealthInfo decodes the first healthinfo message with a json.Decoder and drops what it buffered; its
/// buffer grows in steps that total 512, 1024, 2048 ... bytes: the padded first message must fill such a total so that
/// no byte of the next message is read with it (replaces the former 100 ms sleep after the first message).
#[test]
fn healthinfo_first_message_fills_a_decoder_buffer_size() {
    let first = b"{\"version\":\"3\",\"minio\":{\"info\":{\"deploymentID\":\"x\"}}}\n".to_vec();
    let short = s3lite_api::cmd::healthInfoFirstMessage(first.clone());
    assert_eq!(short.len(), 512);
    assert_eq!(short.last(), Some(&b'\n'));
    assert_eq!(serde_json::from_slice::<Value>(&short).unwrap(), serde_json::from_slice::<Value>(&first).unwrap());
    let mut long = first[..first.len() - 1].to_vec();
    long.extend(std::iter::repeat(b' ').take(1600));
    long.push(b'\n');
    assert_eq!(s3lite_api::cmd::healthInfoFirstMessage(long).len(), 2048);
}

/// Go appends to a nil slice: an object speedtest result without server results carries `"servers":null`, and a nil
/// `config.KVS` is written as `null` (cache, credentials, heal ... in healthinfo's s3.lite.config).
#[test]
fn go_nil_slices_are_written_as_null() {
    let stats = madmin::SpeedTestStats::default();
    assert_eq!(serde_json::to_value(&stats).unwrap()["servers"], Value::Null);
    let back: madmin::SpeedTestStats = serde_json::from_value(serde_json::to_value(&stats).unwrap()).unwrap();
    assert!(back.Servers.is_empty());
    let kvs = s3lite_api::internal::config::KVS::default();
    assert_eq!(serde_json::to_string(&kvs).unwrap(), "null");
    let back: s3lite_api::internal::config::KVS = serde_json::from_str("null").unwrap();
    assert!(back.0.is_empty());
    assert!(s3lite_madmin::SubSystems.Contains("cache") && s3lite_madmin::SubSystems.Contains("credentials"));
}
