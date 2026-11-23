use crate::cmd::endpoint::env::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::cmd::endpoint::env::EndpointCtx;
use crate::prelude::{Error, Result};
use crate::reloc::hostnet::{LOCAL_IP4, check_local_server_addr, get_host_ip, is_local_host, must_split_host_port};
use s3lite_kernel::domain::kernel::hostaddr::{is_host_ip, sort_i_ps};
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use std::sync::Arc;
use std::ops::{Deref, DerefMut};
use crate::domain::kernel::{net, pathx, units};
use crate::domain::kernel::roundtrip::RoundTripper;
use crate::cmd::subsys_log::{boot_log_once_if, internal_log_if};
use crate::reloc::misc::get_url_scheme;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::{HashMap, HashSet};
use crate::s3_client::pkg::set;
use s3lite_time::Timestamp;
use crate::reloc::layout::PoolDisksLayout;
use std::time::Duration;
use crate::internal::{config, logger, mountinfo};
use crate::cmd::SetupType::{DistErasureSetupType, ErasureSDSetupType, ErasureSetupType};
use crate::cmd::setup_type::SetupType;
use crate::cmd::endpoint::endpoint_type::EndpointType;
use crate::cmd::endpoint::node::Node;
use crate::cmd::endpoint::endpoint::Endpoint;
use crate::cmd::endpoint::endpoint_endpoints::peer_serves_port;
use crate::cmd::endpoint::pool_endpoints::PoolEndpoints;

// EndpointServerPools - list of list of endpoints
#[derive(Clone, Default)]
pub struct EndpointServerPools(pub Vec<PoolEndpoints>);

impl Deref for EndpointServerPools {
    type Target = Vec<PoolEndpoints>;
    fn deref(&self) -> &Vec<PoolEndpoints> {
        &self.0
    }
}

impl EndpointServerPools {
// allEndpoints iterates over the endpoints of every pool, in pool order.
    fn all_endpoints(&self) -> impl Iterator<Item = &Endpoint> {
        self.iter().flat_map(|pool| pool.endpoints.iter())
    }

// ESCount returns the total number of erasure sets in this cluster
    pub fn es_count(&self) -> usize {
        self.iter().map(|pool| pool.set_count).sum()
    }

// GetNodes returns a sorted list of nodes in this cluster
    pub fn get_nodes(&self) -> Vec<Node> {
        let mut nodes_map: HashMap<String, Node> = HashMap::new();
        for endpoint in self.all_endpoints() {
            let node = nodes_map.entry(endpoint.url.host.clone()).or_insert_with(|| Node::from_endpoint(endpoint));
            if !node.pools.contains(&endpoint.pool_idx) {
                node.pools.push(endpoint.pool_idx);
            }
        }
        let mut nodes: Vec<Node> = nodes_map.into_values().collect();
        nodes.sort_by(|left, right| left.url.host.cmp(&right.url.host));
        nodes
    }

// GetPoolIdx return pool index
    pub fn get_pool_idx(&self, pool: &str) -> i64 {
        self.iter().position(|endpoint| endpoint.cmd_line == pool).map_or(-1, |id| id as i64)
    }

// Legacy returns 'true' if the s3.lite server commandline was
    // provided with no ellipses pattern, those are considered
    // legacy deployments.
    pub fn legacy(&self) -> bool {
        self.len() == 1 && self[0].legacy
    }

// Add add pool endpoints
    pub fn add_entry(&mut self, zeps: PoolEndpoints) -> Result<()> {
        let mut exist_set = set::new_string_set();
        for endpoint in self.all_endpoints() {
            exist_set.add_entry(endpoint.string());
        }
        // Validate if there are duplicate endpoints across serverPools
        for endpoint in zeps.endpoints.iter() {
            if exist_set.includes(endpoint.string()) {
                return Err(anyhow!("duplicate endpoints found"));
            }
        }
        self.0.push(zeps);
        Ok(())
    }

// Localhost - returns the local hostname from list of endpoints
    pub fn localhost(&self, server: &EndpointCtx) -> String {
        if let Some(endpoint) = self.all_endpoints().find(|endpoint| endpoint.is_local && endpoint.url.host != "") {
            let url = url::URL {
                scheme: endpoint.url.scheme.clone(),
                host: endpoint.url.host.clone(),
                ..Default::default()
            };
            return url.string();
        }
        let mut host = server.srv_host.clone();
        if host == "" {
            host = sort_i_ps(LOCAL_IP4.to_slice())[0].clone();
        }
        format!("{}://{}", get_url_scheme(server.is_tls), net::join_host_port(&host, &server.srv_port))
    }

// LocalDisksPaths returns the disk paths of the local disks
    pub fn local_disks_paths(&self) -> Vec<String> {
        self.all_endpoints().filter(|endpoint| endpoint.is_local).map(|endpoint| endpoint.url.path.clone()).collect()
    }

// NLocalDisksPathsPerPool returns the disk paths of the local disks per pool
    pub fn n_local_disks_paths_per_pool(&self) -> Vec<usize> {
        self.iter().map(|pool| pool.endpoints.iter().filter(|endpoint| endpoint.is_local).count()).collect()
    }

// FirstLocal returns true if the first endpoint is local.
    pub fn first_local(&self) -> bool {
        self[0].endpoints[0].is_local
    }

// HTTPS - returns true if secure for URLEndpointType.
    pub fn https(&self) -> bool {
        self[0].endpoints.https()
    }

// NEndpoints - returns number of endpoints
    pub fn n_endpoints(&self) -> usize {
        self.iter().map(|endpoint| endpoint.endpoints.len()).sum()
    }

// GridHosts will return all peers, including local.
    // in websocket grid compatible format, The local peer
    // is returned as a separate string.
    pub fn grid_hosts(&self) -> (Vec<String>, String) {
        let mut grid_hosts: Vec<String> = Vec::new();
        let mut grid_local = String::new();
        let mut seen_hosts = set::new_string_set();
        for endpoint in self.all_endpoints() {
            let grid_host = endpoint.grid_host();
            if seen_hosts.includes(&grid_host) {
                continue;
            }
            seen_hosts.add_entry(grid_host.clone());

            // Set local endpoint
            if endpoint.is_local {
                grid_local = grid_host.clone();
            }

            grid_hosts.push(grid_host);
        }

        (grid_hosts, grid_local)
    }

// FindGridHostsFromPeer will return a matching peer from provided peer.
    pub fn find_grid_hosts_from_peer(&self, peer: Option<&xnet::Host>) -> String {
        let Some(peer) = peer else {
            return String::new();
        };
        let is_peer = |endpoint: &&Endpoint| {
            !endpoint.is_local && xnet::parse_host(&endpoint.url.host).is_ok_and(|host| host.string() == peer.string())
        };
        self.all_endpoints().find(is_peer).map_or_else(String::new, |endpoint| endpoint.grid_host())
    }

// Hostnames - returns list of unique hostnames
    pub fn hostnames(&self) -> Vec<String> {
        let mut found_set = set::new_string_set();
        for endpoint in self.all_endpoints() {
            if found_set.includes(endpoint.url.hostname()) {
                continue;
            }
            found_set.add_entry(endpoint.url.hostname());
        }
        found_set.to_slice()
    }

// hostsSorted will return all hosts found.
    // The LOCAL host will be nil, but the indexes of all hosts should
    // remain consistent across the cluster.
    pub fn hosts_sorted(&self, srv_port: &str) -> Vec<Option<xnet::Host>> {
        let (mut peers, local_peer) = self.peers(srv_port);
        peers.sort();
        let mut hosts: Vec<Option<xnet::Host>> = (0..peers.len()).map(|_| None).collect();
        for (i, host_str) in peers.iter().enumerate() {
            if *host_str == local_peer {
                continue;
            }
            let host = match xnet::parse_host(host_str) {
                Ok(host) => host,
                Err(error) => {
                    internal_log_if(&GLOBAL_CONTEXT, error, &[]);
                    continue;
                }
            };
            hosts[i] = Some(host);
        }

        hosts
    }

// peers will return all peers, including local.
    // The local peer is returned as a separate string.
    pub(crate) fn peers(&self, srv_port: &str) -> (Vec<String>, String) {
        let mut local = String::new();
        let mut all_set = set::new_string_set();
        for endpoint in self.all_endpoints() {
            if endpoint.type_() != EndpointType::Url {
                continue;
            }

            let peer = endpoint.url.host.clone();
            if endpoint.is_local && peer_serves_port(&peer, srv_port) && local == "" {
                local = peer.clone();
            }

            all_set.add_entry(peer);
        }

        (all_set.to_slice(), local)
    }
}
