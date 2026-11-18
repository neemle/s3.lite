//! PORT OF go-src/cmd/admin-server-info.go (171 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use crate::internal::config;
use crate::internal::kms;
use s3lite_kernel::pkg::envname;
use crate::pkg::net as xnet;

// residentSetBytes is the resident set size of the process (0 where /proc is unavailable).
fn resident_set_bytes() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = statm.split_whitespace().nth(1).and_then(|p| p.parse::<u64>().ok());
    pages.map_or(0, |p| p * 4096)
}

// getLocalServerProperty - returns admin_types.ServerProperties for only the
// local endpoints from given list of endpoints
pub async fn get_local_server_property(app: &AppState, endpoint_server_pools: EndpointServerPools, host: Option<&str>, metrics: bool) -> admin_types::ServerProperties {
    let mut address = app.rt.local_node_name.read().clone();
    if let Some(host) = host {
        address = host.to_string();
    }
    if app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        address = app.rt.local_node_name.read().clone();
    }
    let mut pool_numbers: HashSet<i64> = HashSet::new();
    let mut network: HashMap<String, String> = HashMap::new();
    for ep in endpoint_server_pools.iter() {
        for endpoint in ep.endpoints.iter() {
            if endpoint.is_local {
                pool_numbers.insert(endpoint.pool_idx as i64 + 1);
            }
            let mut node_name = endpoint.host.clone();
            if node_name.is_empty() {
                node_name = address.clone();
            }
            if endpoint.is_local {
                // Only proceed for local endpoints
                network.insert(node_name.clone(), admin_types::ITEM_ONLINE.to_string());
                continue;
            }
            let present = network.contains_key(&node_name);
            if !present {
                match is_server_resolvable(&app.infra, endpoint, Duration::from_secs(5)).await {
                    Ok(()) => {
                        network.insert(node_name.clone(), admin_types::ITEM_ONLINE.to_string());
                    }
                    Err(error) => {
                        if xnet::is_network_or_host_down(&error, false) {
                            network.insert(node_name.clone(), admin_types::ITEM_OFFLINE.to_string());
                        } else if xnet::is_network_or_host_down(&error, true) {
                            network.insert(node_name.clone(), "connection attempt timedout".to_string());
                        }
                    }
                }
            }
        }
    }

    // Rust has no allocator statistics like Go's MemStats: report the resident set size.
    let resident = resident_set_bytes();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get() as isize);

    let mut props = admin_types::ServerProperties {
        endpoint: address.clone(),
        uptime: utc_now().timestamp() - chrono::DateTime::<chrono::Utc>::from(*app.life.boot_time).timestamp(),
        version: VERSION.to_string(),
        commit_id: COMMIT_ID.to_string(),
        network: network,
        mem_stats: admin_types::MemStats {
            alloc: resident,
            total_alloc: 0,
            mallocs: 0,
            frees: 0,
            heap_alloc: resident,
        },
        go_max_procs: cpus,
        num_cpu: cpus,
        runtime_version: format!("rustc/{}", option_env!("CARGO_PKG_RUST_VERSION").unwrap_or("unknown")),
        // Rust has no garbage collector: report an empty GC history.
        gc_stats: Some(admin_types::GCStats::default()),
        srv_env_vars: HashMap::with_capacity(10),
        ..Default::default()
    };

    for pool_number in pool_numbers.iter() {
        props.pool_numbers.push(*pool_number);
    }
    props.pool_numbers.sort();
    props.pool_number = (|| {
        if props.pool_numbers.len() == 1 {
            return props.pool_numbers[0];
        }
        i64::MAX // this indicates that its unset.
    })();

    let sensitive: HashSet<&str> = [
        config::ENV_ACCESS_KEY,
        config::ENV_SECRET_KEY,
        config::ENV_ROOT_USER,
        config::ENV_ROOT_PASSWORD,
        kms::ENV_KMS_SECRET_KEY,
    ].into_iter().collect();
    for (key, value) in std::env::vars() {
        let v = format!("{key}={value}");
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
            props.srv_env_vars.insert(key.to_string(), "*** EXISTS, REDACTED ***".to_string());
            continue;
        }
        props.srv_env_vars.insert(key.to_string(), value.to_string());
    }

    let obj_layer = app.infra.object_layer();
    if let Some(obj_layer) = obj_layer {
        let storage_info = obj_layer.local_storage_info(&GLOBAL_CONTEXT, metrics).await;
        props.state = admin_types::ITEM_ONLINE.to_string();
        props.disks = storage_info.disks;
    } else {
        props.state = admin_types::ITEM_INITIALIZING.to_string();
        props.disks = get_offline_disks("", &app.rt.endpoints.read());
    }

    props
}
