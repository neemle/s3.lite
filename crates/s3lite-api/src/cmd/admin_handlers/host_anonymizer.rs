use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;

/// The names that stand for the hosts in the health report: every spelling of an endpoint (host, host:port,
/// host:port/drivepath, full url (http://host:port/drivepath)) maps to its anonymized form, so replacing any of
/// them at the time of the report is one lookup.
#[derive(Clone, Default)]
pub(crate) struct HostAnonymizer {
    pub(super) names: HashMap<String, String>,
}

impl HostAnonymizer {
/// The names of this deployment: `pool<N>.server<M>` for the endpoints of a distributed setup, `server1` for a
    /// single server.
    pub(crate) fn of_deployment(host: HostPorts<'static>) -> HostAnonymizer {
        if !host.node.is_dist_erasure() {
            return Self::of_single_server(host);
        }
        let mut anonymizer = HostAnonymizer::default();
        let mut hosts = set::new_string_set();
        let mut server_number = 0;
        let pools = host.node.endpoints();
        let endpoints = pools.iter().enumerate().flat_map(|(pool_index, pool)| pool.endpoints.iter().map(move |endpoint| (pool_index, endpoint)));
        for (pool_index, endpoint) in endpoints {
            if !hosts.includes(&endpoint.host) {
                hosts.add_entry(&endpoint.host);
                server_number += 1;
            }
            anonymizer.add_endpoint(endpoint, pool_index as i64 + 1, server_number);
        }
        anonymizer
    }

fn of_single_server(host: HostPorts<'static>) -> HostAnonymizer {
        let mut names = HashMap::from([(host.node.local_node_name(), "server1".to_string())]);
        for endpoint in get_api_endpoints(host).iter().filter(|endpoint| !endpoint.is_empty()) {
            if let Ok(url) = xnet::parse_httpurl(endpoint) {
                // In FS mode the drive names don't include the host.
                // So mapping just the host should be sufficient.
                names.insert(url.host.clone(), "server1".to_string());
            }
        }
        HostAnonymizer { names }
    }

// anonymizeHost - Add entries related to given endpoint
    pub(crate) fn add_endpoint(&mut self, endpoint: &Endpoint, pool_num: i64, server_num: i64) {
        if endpoint.host.is_empty() {
            return;
        }
        let current_url = endpoint.string();
        if self.names.contains_key(&current_url) {
            return;
        }
        // In distributed setup, anonymized addr = 'poolNum.serverNum'
        let new_host = format!("pool{}.server{}", pool_num, server_num);
        let scheme_prefix = endpoint.scheme.clone() + "://";

        // Hostname
        self.map_if_not_present(&endpoint.hostname(), &new_host);

        let mut new_host_port = new_host.clone();
        if !endpoint.port().is_empty() {
            // Host + port
            new_host_port = new_host + ":" + &endpoint.port();
            self.map_if_not_present(&endpoint.host, &new_host_port);
            self.map_if_not_present(&(scheme_prefix.clone() + &endpoint.host), &new_host_port);
        }

        let mut new_host_port_path = new_host_port.clone();
        if !endpoint.path.is_empty() {
            // Host + port + path
            let current_host_port_path = endpoint.host.clone() + &endpoint.path;
            new_host_port_path = new_host_port + &endpoint.path;
            self.map_if_not_present(&current_host_port_path, &new_host_port_path);
            self.map_if_not_present(&(scheme_prefix.clone() + &current_host_port_path), &new_host_port_path);
        }

        // Full url
        self.names.insert(current_url, scheme_prefix + &new_host_port_path);
    }

// mapIfNotPresent - Maps the given key to the value only if the key is not present in the map
    fn map_if_not_present(&mut self, key: &str, value: &str) {
        self.names.entry(key.to_string()).or_insert_with(|| value.to_string());
    }

/// The anonymized form of an address, if the anonymizer knows it.
    pub(crate) fn get(&self, address: &str) -> Option<&String> {
        self.names.get(address)
    }
}
