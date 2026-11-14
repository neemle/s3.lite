//! PORT OF go-src/cmd/admin-server-info.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use crate::internal::config;
use crate::internal::kms;
use crate::pkg::net as xnet;
use crate::vendor::net_http as http;
use crate::vendor::runtime;
use crate::vendor::debug;

// getLocalServerProperty - returns madmin.ServerProperties for only the
// local endpoints from given list of endpoints
pub async fn getLocalServerProperty(endpointServerPools: EndpointServerPools, r: Option<&http::Request>, metrics: bool) -> madmin::ServerProperties {
    let mut addr = globalLocalNodeName.read().clone();
    if let Some(r) = r {
        addr = r.Host.clone();
    }
    if globalIsDistErasure.load(std::sync::atomic::Ordering::SeqCst) {
        addr = globalLocalNodeName.read().clone();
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
                match isServerResolvable(endpoint, Duration::from_secs(5)).await {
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

    // TODO(port): runtime.MemStats / runtime.ReadMemStats have no Rust equivalent
    let mut memstats = runtime::MemStats::default();
    runtime::ReadMemStats(&mut memstats);

    // TODO(port): debug.GCStats / debug.ReadGCStats have no Rust equivalent
    let mut gcStats = debug::GCStats {
        // If stats.PauseQuantiles is non-empty, ReadGCStats fills
        // it with quantiles summarizing the distribution of pause time.
        // For example, if len(stats.PauseQuantiles) is 5, it will be
        // filled with the minimum, 25%, 50%, 75%, and maximum pause times.
        PauseQuantiles: vec![Duration::default(); 5],
        ..Default::default()
    };
    debug::ReadGCStats(&mut gcStats);
    // Truncate GC stats to max 5 entries.
    if gcStats.PauseEnd.len() > 5 {
        gcStats.PauseEnd = gcStats.PauseEnd[gcStats.PauseEnd.len() - 5..].to_vec();
    }
    if gcStats.Pause.len() > 5 {
        gcStats.Pause = gcStats.Pause[gcStats.Pause.len() - 5..].to_vec();
    }

    let mut props = madmin::ServerProperties {
        Endpoint: addr.clone(),
        Uptime: UTCNow().timestamp() - chrono::DateTime::<chrono::Utc>::from(*globalBootTime).timestamp(),
        Version: Version.to_string(),
        CommitID: CommitID.to_string(),
        Network: network,
        MemStats: madmin::MemStats {
            Alloc: memstats.Alloc,
            TotalAlloc: memstats.TotalAlloc,
            Mallocs: memstats.Mallocs,
            Frees: memstats.Frees,
            HeapAlloc: memstats.HeapAlloc,
        },
        GoMaxProcs: runtime::GOMAXPROCS(0),
        NumCPU: runtime::NumCPU(),
        RuntimeVersion: runtime::Version(),
        GCStats: Some(madmin::GCStats {
            LastGC: gcStats.LastGC,
            NumGC: gcStats.NumGC,
            PauseTotal: gcStats.PauseTotal,
            Pause: gcStats.Pause.clone(),
            PauseEnd: gcStats.PauseEnd.clone(),
        }),
        MinioEnvVars: HashMap::with_capacity(10),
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
        config::EnvMinIOSubnetAPIKey,
        kms::EnvKMSSecretKey,
    ].into_iter().collect();
    for (key, value) in std::env::vars() {
        let v = format!("{}={}", key, value);
        if !v.starts_with("MINIO") && !v.starts_with("_MINIO") {
            continue;
        }
        let split: Vec<&str> = v.splitn(2, "=").collect();
        let key = split[0];
        let mut value = "";
        if split.len() > 1 {
            value = split[1];
        }

        // Do not send sensitive creds.
        if sensitive.contains(key) || key.to_lowercase().contains("password") || key.to_lowercase().ends_with("key") {
            props.MinioEnvVars.insert(key.to_string(), "*** EXISTS, REDACTED ***".to_string());
            continue;
        }
        props.MinioEnvVars.insert(key.to_string(), value.to_string());
    }

    let objLayer = newObjectLayerFn();
    if let Some(objLayer) = objLayer {
        let storageInfo = objLayer.LocalStorageInfo(&GlobalContext, metrics).await;
        props.State = madmin::ItemOnline.to_string();
        props.Disks = storageInfo.Disks;
    } else {
        props.State = madmin::ItemInitializing.to_string();
        props.Disks = getOfflineDisks("", &globalEndpoints.read());
    }

    props
}
