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
use crate::cmd::endpoint::endpoint::Endpoint;
use crate::cmd::endpoint::local_pool::host_i_ps;
use crate::cmd::endpoint::endpoints::Endpoints;

pub(crate) fn is_valid_url_endpoint(url: &url::URL) -> bool {
    // URL style of endpoint.
    // Valid URL style endpoint is
    // - Scheme field must contain "http" or "https"
    // - All field should be empty except Host and Path.
    
    (url.scheme == "http" || url.scheme == "https") &&
        url.user.is_none() && url.opaque == "" && !url.force_query &&
        url.raw_query == "" && url.fragment == ""
}

// isEmptyEndpointPath - check whether given path is empty or a root.
fn is_empty_endpoint_path(path: &str) -> bool {
    path == "" || path == SLASH_SEPARATOR || path == "\\"
}

// validateEndpointPort - the port of a URL style endpoint must be a number in 1..=65535.
fn validate_endpoint_port(port: &str) -> Result<()> {
    let Ok(port) = port.parse::<isize>() else {
        return Err(anyhow!("invalid URL endpoint format: invalid port number"));
    };
    if !(1..=65535).contains(&port) {
        return Err(anyhow!("invalid URL endpoint format: port number must be between 1 to 65535"));
    }
    Ok(())
}

// endpointHostName - extracts the host name (without port and IPv6 zone) of a URL style endpoint.
fn endpoint_host_name(url_host: &str) -> Result<String> {
    let mut host = match net::split_host_port(url_host) {
        Err(error) => {
            if !error.to_string().contains("missing port in address") {
                return Err(anyhow!("invalid URL endpoint format: {}", error));
            }
            url_host.to_string()
        }
        Ok((host, port)) => {
            validate_endpoint_port(&port)?;
            host.to_string()
        }
    };
    if let Some(i) = host.find('%') {
        host.truncate(i);
    }
    Ok(host)
}

// parseURLStyleEndpoint - validates a URL style endpoint and normalizes its path.
fn parse_url_style_endpoint(mut url: url::URL) -> Result<url::URL> {
    // URL style of endpoint.
    // Valid URL style endpoint is
    // - Scheme field must contain "http" or "https"
    // - All field should be empty except Host and Path.
    if !is_valid_url_endpoint(&url) {
        return Err(anyhow!("invalid URL endpoint format"));
    }

    if endpoint_host_name(&url.host)? == "" {
        return Err(anyhow!("invalid URL endpoint format: empty host name"));
    }

    // As this is path in the URL, we should use path package, not filepath package.
    url.path = pathx::clean(&url.path);
    if is_empty_endpoint_path(&url.path) {
        return Err(anyhow!("empty or root path is not supported in URL endpoint"));
    }
    Ok(url)
}

// parsePathStyleEndpoint - builds a local path style endpoint URL from an argument.
fn parse_path_style_endpoint(arg: &str, working_dir: std::io::Result<std::path::PathBuf>) -> Result<url::URL> {
    // Only check if the arg is an ip address and ask for scheme since its absent.
    // localhost, example.com, any FQDN cannot be disambiguated from a regular file path such as
    // /mnt/export1. So we go ahead and start s3.lite in FS mode in these cases.
    if is_host_ip(arg) {
        return Err(anyhow!("invalid URL endpoint format: missing scheme http or https"));
    }
    Ok(url::URL { path: absolute_endpoint_path(arg, working_dir)?, ..Default::default() })
}

// absoluteEndpointPath - the clean absolute form of a path argument; only a relative one needs the working directory.
fn absolute_endpoint_path(arg: &str, working_dir: std::io::Result<std::path::PathBuf>) -> Result<String> {
    let absolute = if std::path::Path::new(arg).is_absolute() {
        std::path::PathBuf::from(arg)
    } else {
        working_dir.map_err(|error| anyhow!("absolute path failed {}", error))?.join(arg)
    };
    Ok(pathx::clean(&absolute.to_string_lossy()))
}

// NewEndpoint - returns new endpoint based on given arguments.
pub fn new_endpoint(arg: &str) -> Result<Endpoint> {
    if is_empty_endpoint_path(arg) {
        return Err(anyhow!("empty or root endpoint is not supported"));
    }

    let (url, is_local) = match url::parse_text(arg) {
        Ok(parsed) if parsed.host != "" => (parse_url_style_endpoint(parsed)?, false),
        _ => (parse_path_style_endpoint(arg, std::env::current_dir())?, true),
    };

    Ok(Endpoint {
        url: url,
        is_local: is_local,
        pool_idx: -1,
        set_idx: -1,
        disk_idx: -1,
    })
}

// peerServesPort - true if the "host:port" peer address uses the given server port.
pub(super) fn peer_serves_port(peer: &str, srv_port: &str) -> bool {
    let (_, port) = must_split_host_port(peer);
    port == srv_port
}

pub(crate) fn host_resolve_to_localhost(endpoint: &Endpoint) -> bool {
    let Ok(host_i_ps) = get_host_ip(&endpoint.url.hostname()) else {
        return false;
    };
    host_i_ps.to_slice().iter().all(|host_ip| host_ip.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()))
}

// unifyLocalityPerHost - an endpoint is local when any endpoint of the same host was found local.
pub(super) fn unify_locality_per_host(endpoints: &mut [Endpoint]) {
    let local_hosts: HashSet<String> =
        endpoints.iter().filter(|ep| ep.is_local).map(|ep| ep.url.host.clone()).collect();
    for ep in endpoints.iter_mut() {
        ep.is_local = local_hosts.contains(&ep.url.host);
    }
}

// NewEndpoints - returns new endpoint list based on input args.
pub(crate) fn new_endpoints(args: &[String]) -> Result<Endpoints> {
    let mut endpoints = Endpoints::default();
    let mut first: Option<(EndpointType, String)> = None;

    let mut unique_args = set::new_string_set();
    // Loop through args and adds to endpoint list.
    for arg in args.iter() {
        let endpoint = match new_endpoint(arg) {
            Ok(endpoint) => endpoint,
            Err(error) => return Err(anyhow!("'{}': {}", arg, error.to_string())),
        };

        // All endpoints have to be same type and scheme if applicable.
        let (endpoint_type, scheme) = first.get_or_insert_with(|| (endpoint.type_(), endpoint.url.scheme.clone()));
        if endpoint.type_() != *endpoint_type {
            return Err(anyhow!("mixed style endpoints are not supported"));
        } else if endpoint.url.scheme != *scheme {
            return Err(anyhow!("mixed scheme is not supported"));
        }

        let arg = endpoint.string();
        if unique_args.includes(&arg) {
            return Err(anyhow!("duplicate endpoints found"));
        }
        unique_args.add_entry(arg);
        endpoints.push(endpoint);
    }

    Ok(endpoints)
}

// Checks if there are any cross device mounts.
pub(crate) fn check_cross_device_mounts(endpoints: &Endpoints) -> Result<()> {
    // The path of a local endpoint is absolute already: a path style endpoint is made absolute when it is parsed and the
    // path of a URL style one starts with a slash.
    let local_paths: Vec<String> =
        endpoints.iter().filter(|endpoint| endpoint.is_local).map(|endpoint| endpoint.url.path.clone()).collect();
    mountinfo::check_cross_device(&local_paths)
}

// wrapUnableToResolveDNS - the error logged while a pool endpoint host does not resolve yet.
pub(super) fn wrap_unable_to_resolve_dns(endpoint: &Endpoint, err: Error) -> Error {
    anyhow!("Unable to resolve DNS for {}: {}", endpoint.string(), err)
}

// isAssumedLocalPoolEndpoint - endpoints without a host (paths) and the explicitly configured
// local server of an orchestrated deployment are local without any DNS lookup.
pub(super) fn is_assumed_local_pool_endpoint(server: &EndpointCtx, endpoint: &Endpoint) -> bool {
    endpoint.url.host == "" || (server.orchestrated && server.server_local == endpoint.url.host)
}

pub(crate) fn is_empty_layout(pools_layout: &[PoolDisksLayout]) -> bool {
    pools_layout.len() == 0 || pools_layout[0].layout.len() == 0 || pools_layout[0].layout[0].len() == 0 || pools_layout[0].layout[0][0].len() == 0
}

pub(crate) fn is_single_drive_layout(pools_layout: &[PoolDisksLayout]) -> bool {
    pools_layout.len() == 1 && pools_layout[0].layout.len() == 1 && pools_layout[0].layout[0].len() == 1
}

// invalidErasureEndpoints - the config error for an invalid erasure endpoints layout.
pub(super) fn invalid_erasure_endpoints(message: &str) -> Error {
    config::err_invalid_erasure_endpoints(None).msg(message).into()
}

// invalidEndpoint - the config error for an invalid single endpoint.
fn invalid_endpoint(message: &str) -> Error {
    config::err_invalid_endpoint(None).msg(message).into()
}

// singleDriveEndpoints - the single drive erasure setup of a layout with one path style endpoint.
pub(super) fn single_drive_endpoints(pools_layout: &[PoolDisksLayout], server: &EndpointCtx) -> Result<(Vec<Endpoints>, SetupType)> {
    let mut endpoint = new_endpoint(&pools_layout[0].layout[0][0])?;
    endpoint.update_is_local(server)?;
    if endpoint.type_() != EndpointType::Path {
        return Err(invalid_endpoint("use path style endpoint for single node setup"));
    }

    endpoint.set_pool_index(0);
    endpoint.set_set_index(0);
    endpoint.set_disk_index(0);

    let mut endpoints = Endpoints::default();
    endpoints.push(endpoint);

    // Check for cross device mounts if any.
    if let Err(error) = check_cross_device_mounts(&endpoints) {
        return Err(invalid_endpoint(&error.to_string()));
    }

    Ok((vec![endpoints], ErasureSDSetupType))
}

// poolLayoutEndpoints - converts the sets of one pool layout to the indexed endpoints of that pool.
pub(super) fn pool_layout_endpoints(pool_idx: usize, pool: &PoolDisksLayout) -> Result<Endpoints> {
    let mut endpoints = Endpoints::default();
    for (set_idx, set_layout) in pool.layout.iter().enumerate() {
        // Convert args to endpoints
        let mut eps = new_endpoints(set_layout).map_err(|error| invalid_erasure_endpoints(&error.to_string()))?;

        // Check for cross device mounts if any.
        check_cross_device_mounts(&eps).map_err(|error| invalid_erasure_endpoints(&error.to_string()))?;

        for (disk_idx, endpoint) in eps.iter_mut().enumerate() {
            endpoint.set_pool_index(pool_idx as i64);
            endpoint.set_set_index(set_idx as i64);
            endpoint.set_disk_index(disk_idx as i64);
        }

        endpoints.extend(eps.0);
    }

    if endpoints.len() == 0 {
        return Err(invalid_erasure_endpoints("invalid number of endpoints"));
    }
    Ok(endpoints)
}
