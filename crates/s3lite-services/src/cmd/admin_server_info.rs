//! PORT OF go-src/cmd/admin-server-info.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use crate::internal::config;
use crate::internal::kms;
use s3lite_kernel::pkg::envname;
use crate::pkg::net as xnet;
use crate::vendor::net_http as http;

// residentSetBytes is the resident set size of the process (0 where /proc is unavailable).
fn residentSetBytes() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = statm.split_whitespace().nth(1).and_then(|p| p.parse::<u64>().ok());
    pages.map_or(0, |p| p * 4096)
}

// getLocalServerProperty - returns madmin.ServerProperties for only the
// local endpoints from given list of endpoints
pub async fn getLocalServerProperty(app: &AppState, endpointServerPools: EndpointServerPools, r: Option<&http::Request>, metrics: bool) -> madmin::ServerProperties {
    let mut addr = app.rt.local_node_name.read().clone();
    if let Some(r) = r {
        addr = r.Host.clone();
    }
    if app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        addr = app.rt.local_node_name.read().clone();
    }
    let mut poolNumbers: HashSet<i64> = HashSet::new();
    let mut network: HashMap<String, String> = HashMap::new();
    for ep in endpointServerPools.iter() {
        for endpoint in ep.Endpoints.iter() {
            if endpoint.IsLocal {
                poolNumbers.insert(endpoint.PoolIdx as i64 + 1);
            }
            let mut nodeName = endpoint.Host.clone();
            if nodeName == "" {
                nodeName = addr.clone();
            }
            if endpoint.IsLocal {
                // Only proceed for local endpoints
                network.insert(nodeName.clone(), madmin::ItemOnline.to_string());
                continue;
            }
            let present = network.contains_key(&nodeName);
            if !present {
                match isServerResolvable(&app.infra, endpoint, Duration::from_secs(5)).await {
                    Ok(()) => {
                        network.insert(nodeName.clone(), madmin::ItemOnline.to_string());
                    }
                    Err(err) => {
                        if xnet::IsNetworkOrHostDown(&err, false) {
                            network.insert(nodeName.clone(), madmin::ItemOffline.to_string());
                        } else if xnet::IsNetworkOrHostDown(&err, true) {
                            network.insert(nodeName.clone(), "connection attempt timedout".to_string());
                        }
                    }
                }
            }
        }
    }

    // Rust has no allocator statistics like Go's MemStats: report the resident set size.
    let resident = residentSetBytes();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get() as isize);

    let mut props = madmin::ServerProperties {
        Endpoint: addr.clone(),
        Uptime: UTCNow().timestamp() - chrono::DateTime::<chrono::Utc>::from(*app.life.boot_time).timestamp(),
        Version: Version.to_string(),
        CommitID: CommitID.to_string(),
        Network: network,
        MemStats: madmin::MemStats {
            Alloc: resident,
            TotalAlloc: 0,
            Mallocs: 0,
            Frees: 0,
            HeapAlloc: resident,
        },
        GoMaxProcs: cpus,
        NumCPU: cpus,
        RuntimeVersion: format!("rustc/{}", option_env!("CARGO_PKG_RUST_VERSION").unwrap_or("unknown")),
        // Rust has no garbage collector: report an empty GC history.
        GCStats: Some(madmin::GCStats::default()),
        SrvEnvVars: HashMap::with_capacity(10),
        ..Default::default()
    };

    for poolNumber in poolNumbers.iter() {
        props.PoolNumbers.push(*poolNumber);
    }
    props.PoolNumbers.sort();
    props.PoolNumber = (|| {
        if props.PoolNumbers.len() == 1 {
            return props.PoolNumbers[0];
        }
        i64::MAX // this indicates that its unset.
    })();

    let sensitive: HashSet<&str> = [
        config::EnvAccessKey,
        config::EnvSecretKey,
        config::EnvRootUser,
        config::EnvRootPassword,
        config::EnvSrvSubnetAPIKey,
        kms::EnvKMSSecretKey,
    ].into_iter().collect();
    for (key, value) in std::env::vars() {
        let v = format!("{}={}", key, value);
        // The variables of the server, under their primary or a legacy spelling.
        if !envname::canonical(&key).trim_start_matches('_').starts_with("S3LITE_") {
            continue;
        }
        let split: Vec<&str> = v.splitn(2, "=").collect();
        let key = split[0];
        let mut value = "";
        if split.len() > 1 {
            value = split[1];
        }

        // Do not send sensitive creds.
        if sensitive.contains(envname::canonical(key).as_ref()) || key.to_lowercase().contains("password") || key.to_lowercase().ends_with("key") {
            props.SrvEnvVars.insert(key.to_string(), "*** EXISTS, REDACTED ***".to_string());
            continue;
        }
        props.SrvEnvVars.insert(key.to_string(), value.to_string());
    }

    let objLayer = newObjectLayerFn();
    if let Some(objLayer) = objLayer {
        let storageInfo = objLayer.LocalStorageInfo(&GlobalContext, metrics).await;
        props.State = madmin::ItemOnline.to_string();
        props.Disks = storageInfo.Disks;
    } else {
        props.State = madmin::ItemInitializing.to_string();
        props.Disks = getOfflineDisks("", &app.rt.endpoints.read());
    }

    props
}
