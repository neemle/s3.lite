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
use crate::cmd::endpoint::proxy_endpoint::ProxyEndpoint;
use crate::cmd::endpoint::endpoint::Endpoint;
use crate::cmd::endpoint::endpoint_endpoints::{invalid_erasure_endpoints, is_empty_layout, is_single_drive_layout, pool_layout_endpoints, single_drive_endpoints};
use crate::cmd::endpoint::proxy_domain::update_domain_i_ps;
use crate::cmd::endpoint::endpoint_server_pools::EndpointServerPools;
use crate::cmd::endpoint::endpoints::Endpoints;
use crate::cmd::endpoint::pool_endpoint_list::PoolEndpointList;
use crate::cmd::endpoint::constants::LOCALITY_RETRY_PERIOD;
use crate::cmd::endpoint::local_endpoint_stats::LocalEndpointStats;

// localEndpointStats - counts the local URL style endpoints and collects their hosts and ports.
fn local_endpoint_stats(endpoints: &Endpoints, server_addr_port: &str) -> LocalEndpointStats {
    let mut stats = LocalEndpointStats {
        count: 0,
        host_set: set::new_string_set(),
        port_set: set::new_string_set(),
    };
    for endpoint in endpoints.iter().filter(|endpoint| endpoint.is_local && endpoint.url.host != "") {
        stats.host_set.add_entry(endpoint.url.hostname());

        let port = match net::split_host_port(&endpoint.url.host) {
            Ok((_, port)) => port.to_string(),
            Err(_) => server_addr_port.to_string(),
        };
        stats.port_set.add_entry(port);

        stats.count += 1;
    }
    stats
}

// hostIPs - the IPs a host resolves to (none for an empty host). The locality discovery resolved every host of the
// pool already and the resolver remembers what it found, so a lookup here has an answer.
pub(super) fn host_i_ps(host: &str) -> set::StringSet {
    if host == "" {
        return set::StringSet::default();
    }
    get_host_ip(host).unwrap_or_default()
}

// recordPathIPs - remembers the IPs serving a path, failing when another address already serves it.
fn record_path_i_ps(
    path_ip_map: &mut HashMap<String, set::StringSet>,
    path: &str,
    host_ip_set: set::StringSet,
) -> Result<()> {
    let Some(ip_set) = path_ip_map.get(path).cloned() else {
        path_ip_map.insert(path.to_string(), host_ip_set);
        return Ok(());
    };
    if !ip_set.intersection(host_ip_set.clone()).is_blank() {
        return Err(invalid_erasure_endpoints(&format!(
            "same path '{}' can not be served by different port on same address",
            path
        )));
    }
    path_ip_map.insert(path.to_string(), ip_set.union(host_ip_set));
    Ok(())
}

// checkPathsNotSharedAcrossPorts - checks whether same path is not used in endpoints of a host on different port.
// Only verify this on baremetal setups, DNS is not available in orchestrated
// environments so we can't do much here.
fn check_paths_not_shared_across_ports(endpoints: &Endpoints) -> Result<()> {
    let mut path_ip_map: HashMap<String, set::StringSet> = HashMap::new();
    for endpoint in endpoints.iter() {
        record_path_i_ps(&mut path_ip_map, &endpoint.url.path, host_i_ps(&endpoint.url.hostname()))?;
    }
    Ok(())
}

// checkLocalPathsUnique - checks whether same path is used for more than 1 local endpoints.
fn check_local_paths_unique(endpoints: &Endpoints) -> Result<()> {
    let mut local_path_set = set::create_string_set(Vec::<String>::new());
    for endpoint in endpoints.iter().filter(|endpoint| endpoint.is_local) {
        if local_path_set.includes(&endpoint.url.path) {
            return Err(invalid_erasure_endpoints(&format!(
                "path '{}' cannot be served by different address on same server",
                endpoint.url.path
            )));
        }
        local_path_set.add_entry(endpoint.url.path.clone());
    }
    Ok(())
}

// addMissingPort - adds the server port to an endpoint host without one; a local endpoint
// on a different port than the server one becomes remote.
fn add_missing_port(endpoint: &mut Endpoint, server_addr_port: &str) {
    match net::split_host_port(&endpoint.url.host) {
        Err(_) => {
            endpoint.url.host = net::join_host_port(&endpoint.url.host, server_addr_port);
        }
        // If endpoint is local, but port is different than serverAddrPort, then make it as remote.
        Ok((_, port)) if endpoint.is_local && server_addr_port != port => endpoint.is_local = false,
        Ok(_) => {}
    }
}

// validatePoolEndpoints - validates the resolved endpoints of one pool, adds the missing ports
// to them and records their hosts in `uniqueArgs`.
fn validate_pool_endpoints(
    endpoints: &mut Endpoints,
    server_addr_port: &str,
    server: &EndpointCtx,
    unique_args: &mut set::StringSet,
) -> Result<()> {
    // Here all endpoints are URL style.
    let local = local_endpoint_stats(endpoints, server_addr_port);

    // If not orchestrated
    // and not setup in reverse proxy
    if !server.orchestrated && !server.reverse_proxy_ci {
        check_paths_not_shared_across_ports(endpoints)?;
    }

    check_local_paths_unique(endpoints)?;

    // Add missing port in all endpoints.
    for endpoint in endpoints.iter_mut().filter(|endpoint| endpoint.url.host != "") {
        add_missing_port(endpoint, server_addr_port);
    }

    // All endpoints are pointing to local host
    // If all endpoints have same port number, Just treat it as local erasure setup
    // using URL style endpoints.
    // Even though all endpoints are local, but those endpoints use different ports.
    // This means it is DistErasure setup.
    if endpoints.len() == local.count && local.port_set.to_slice().len() == 1 && local.host_set.to_slice().len() > 1 {
        return Err(invalid_erasure_endpoints("all local endpoints should not have different hostnames/ips"));
    }

    for endpoint in endpoints.iter() {
        if endpoint.url.host != "" {
            unique_args.add_entry(endpoint.url.host.clone());
        } else {
            unique_args.add_entry(net::join_host_port("localhost", server_addr_port));
        }
    }
    Ok(())
}

// poolSetupType - Erasure setup when all endpoints are path style, otherwise
// Erasure on a single host and DistErasure on several.
fn pool_setup_type(first_endpoint_type: EndpointType, erasure_type: bool) -> SetupType {
    match first_endpoint_type {
        EndpointType::Path => ErasureSetupType,
        EndpointType::Url if erasure_type => ErasureSetupType,
        EndpointType::Url => DistErasureSetupType,
    }
}

// CreatePoolEndpoints creates a list of endpoints per pool, resolves their relevant hostnames and
// discovers those are local or remote.
pub(crate) fn create_pool_endpoints(
    server_addr: &str,
    pools_layout: &[PoolDisksLayout],
    server: &EndpointCtx,
) -> Result<(Vec<Endpoints>, SetupType)> {
    if is_empty_layout(pools_layout) {
        return Err(invalid_erasure_endpoints("invalid number of endpoints"));
    }

    // Check whether serverAddr is valid for this host.
    let server_addr_port = check_local_server_addr(server_addr)?.port.string();

    // For single arg, return single drive EC setup.
    if is_single_drive_layout(pools_layout) {
        return single_drive_endpoints(pools_layout, server);
    }

    let mut pool_endpoints = PoolEndpointList(vec![Endpoints::default(); pools_layout.len()]);
    for (pool_idx, pool) in pools_layout.iter().enumerate() {
        pool_endpoints[pool_idx] = pool_layout_endpoints(pool_idx, pool)?;
    }

    if let Err(error) = pool_endpoints.update_is_local(server, LOCALITY_RETRY_PERIOD) {
        return Err(invalid_erasure_endpoints(&error.to_string()));
    }

    let mut unique_args = set::new_string_set();
    for endpoints in pool_endpoints.iter_mut() {
        validate_pool_endpoints(endpoints, &server_addr_port, server, &mut unique_args)?;
    }

    if !server.public_ips_configured {
        update_domain_i_ps(unique_args.clone(), server);
    }

    let erasure_type = unique_args.to_slice().len() == 1;
    let setup_type = pool_setup_type(pool_endpoints[0][0].type_(), erasure_type);

    Ok((pool_endpoints.0, setup_type))
}

// GetLocalPeer - returns local peer value, returns globalSrvAddr
// for FS and Erasure mode. In case of distributed server return
// the first element from the set of peers which indicate that
// they are local. There is always one entry that is local
// even with repeated server endpoints.
pub fn get_local_peer(endpoint_server_pools: &EndpointServerPools, host: &str, port: &str) -> String {
    let mut peer_set = set::new_string_set();
    for ep in endpoint_server_pools.iter() {
        for endpoint in ep.endpoints.iter() {
            if endpoint.type_() != EndpointType::Url {
                continue;
            }
            if endpoint.is_local {
                peer_set.add_entry(endpoint.url.host.clone());
            }
        }
    }
    if peer_set.is_blank() {
        // Local peer can be empty in FS or Erasure coded mode.
        // If so, return globalSrvHost + globalSrvPort value.
        if host != "" {
            return net::join_host_port(host, port);
        }

        return net::join_host_port("127.0.0.1", port);
    }
    peer_set.to_slice()[0].clone()
}

// GetProxyEndpointLocalIndex returns index of the local proxy endpoint
pub fn get_proxy_endpoint_local_index(proxy_eps: &[ProxyEndpoint]) -> i64 {
    for (i, pep) in proxy_eps.iter().enumerate() {
        if pep.is_local {
            return i as i64;
        }
    }
    -1
}
