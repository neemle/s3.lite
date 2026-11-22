//! Items lowered out of `cmd/admin_server_info` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::COMMIT_ID;
use std::time::Duration;
use s3lite_types::cmd::Endpoint;
use s3lite_types::cmd::EndpointServerPools;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_service_core::cmd::VERSION;
use crate::get_offline_disks;
use s3lite_service_core::cmd::is_server_resolvable;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types as admin_types;
use crate::internal::config;
use s3lite_crypto::internal::kms;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::net as xnet;

// residentSetBytes is the resident set size of the process (0 where /proc is unavailable).
pub fn resident_set_bytes() -> u64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = statm.split_whitespace().nth(1).and_then(|pages| pages.parse::<u64>().ok());
    pages.map_or(0, |pages| pages * 4096)
}

// The state of the nodes behind the local endpoints, by node name, and the pools those endpoints belong to.
pub struct LocalNodeStates<'a> {
    pub app: &'a AppState,
    pub local_address: String,
    pub network: HashMap<String, String>,
    pub pool_numbers: HashSet<i64>,
}

impl<'a> LocalNodeStates<'a> {
    pub async fn collect(app: &'a AppState, endpoint_server_pools: &EndpointServerPools, local_address: String) -> Self {
        let mut states = Self { app, local_address, network: HashMap::new(), pool_numbers: HashSet::new() };
        for pool in endpoint_server_pools.iter() {
            for endpoint in pool.endpoints.iter() {
                states.visit(endpoint).await;
            }
        }
        states
    }

    pub async fn visit(&mut self, endpoint: &Endpoint) {
        if endpoint.is_local {
            self.pool_numbers.insert(endpoint.pool_idx as i64 + 1);
        }
        let node_name = if endpoint.host.is_empty() { self.local_address.clone() } else { endpoint.host.clone() };
        if endpoint.is_local {
            // Only proceed for local endpoints
            self.network.insert(node_name, admin_types::ITEM_ONLINE.to_string());
            return;
        }
        if self.network.contains_key(&node_name) {
            return;
        }
        if let Some(state) = self.remote_state(endpoint).await {
            self.network.insert(node_name, state);
        }
    }

    // The state of a remote node; none when the probe failed for a reason that says nothing about the node.
    pub async fn remote_state(&self, endpoint: &Endpoint) -> Option<String> {
        match is_server_resolvable(&self.app.infra, endpoint, Duration::from_secs(5)).await {
            Ok(()) => Some(admin_types::ITEM_ONLINE.to_string()),
            Err(error) if xnet::is_network_or_host_down(&error, false) => Some(admin_types::ITEM_OFFLINE.to_string()),
            Err(error) if xnet::is_network_or_host_down(&error, true) => Some("connection attempt timedout".to_string()),
            Err(_) => None,
        }
    }
}

// The environment of the server (the S3LITE_ variables) with the secrets redacted.
pub fn server_env_vars() -> HashMap<String, String> {
    let sensitive: HashSet<&str> = [
        config::ENV_ACCESS_KEY,
        config::ENV_SECRET_KEY,
        config::ENV_ROOT_USER,
        config::ENV_ROOT_PASSWORD,
        kms::ENV_KMS_SECRET_KEY,
    ].into_iter().collect();
    let mut env_vars = HashMap::with_capacity(10);
    for (key, value) in std::env::vars() {
        // The variables of the server, under their primary or a legacy spelling.
        if !envname::canonical(&key).trim_start_matches('_').starts_with("S3LITE_") {
            continue;
        }
        // Do not send sensitive creds.
        let lowercase_key = key.to_lowercase();
        let redact = sensitive.contains(envname::canonical(&key).as_ref()) || lowercase_key.contains("password") || lowercase_key.ends_with("key");
        env_vars.insert(key, if redact { "*** EXISTS, REDACTED ***".to_string() } else { value });
    }
    env_vars
}

// The properties of this process: version, uptime, memory, environment, and the nodes and pools of the local endpoints.
pub fn process_properties(app: &AppState, address: String, node_states: LocalNodeStates<'_>) -> admin_types::ServerProperties {
    // Rust has no allocator statistics like Go's MemStats: report the resident set size.
    let resident = resident_set_bytes();
    let cpus = std::thread::available_parallelism().map_or(1, |parallelism| parallelism.get() as isize);

    let mut pool_numbers: Vec<i64> = node_states.pool_numbers.into_iter().collect();
    pool_numbers.sort();
    // i64::MAX indicates that the pool number is unset.
    let pool_number = if pool_numbers.len() == 1 { pool_numbers[0] } else { i64::MAX };
    admin_types::ServerProperties {
        endpoint: address,
        uptime: utc_now().timestamp() - chrono::DateTime::<chrono::Utc>::from(*app.life.boot_time).timestamp(),
        version: VERSION.to_string(),
        commit_id: COMMIT_ID.to_string(),
        network: node_states.network,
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
        srv_env_vars: server_env_vars(),
        pool_numbers,
        pool_number,
        ..Default::default()
    }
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
    let node_states = LocalNodeStates::collect(app, &endpoint_server_pools, address.clone()).await;
    let mut props = process_properties(app, address, node_states);

    if let Some(obj_layer) = app.infra.object_layer() {
        let storage_info = obj_layer.local_storage_info(&GLOBAL_CONTEXT, metrics).await;
        props.state = admin_types::ITEM_ONLINE.to_string();
        props.disks = storage_info.disks;
    } else {
        props.state = admin_types::ITEM_INITIALIZING.to_string();
        props.disks = get_offline_disks("", &app.rt.endpoints.read());
    }

    props
}
