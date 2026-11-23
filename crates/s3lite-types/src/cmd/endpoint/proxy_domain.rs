use crate::cmd::endpoint::env::EndpointCtx;
use crate::reloc::hostnet::get_host_ip;
use std::sync::Arc;
use crate::domain::kernel::net;
use crate::domain::kernel::roundtrip::RoundTripper;
use crate::s3_client::pkg::set;
use crate::cmd::endpoint::EndpointType;
use crate::cmd::endpoint::ProxyEndpoint;
use crate::cmd::endpoint::EndpointServerPools;

// GetProxyEndpoints - get all endpoints that can be used to proxy list request.
pub fn get_proxy_endpoints(endpoint_server_pools: &EndpointServerPools, transport: Option<Arc<dyn RoundTripper>>) -> Vec<ProxyEndpoint> {
    let mut proxy_eps: Vec<ProxyEndpoint> = Vec::new();

    let mut proxy_ep_set = set::new_string_set();

    for ep in endpoint_server_pools.iter() {
        for endpoint in ep.endpoints.iter() {
            if endpoint.type_() != EndpointType::Url {
                continue;
            }

            let host = endpoint.url.host.clone();
            if proxy_ep_set.includes(&host) {
                continue;
            }
            proxy_ep_set.add_entry(host);

            proxy_eps.push(ProxyEndpoint {
                endpoint: endpoint.clone(),
                transport: transport.clone(),
            });
        }
    }
    proxy_eps
}

// splitEndpointHostPort - splits an endpoint host into host and port, a missing port defaults to
// `defaultPort`. None when the endpoint host is malformed.
fn split_endpoint_host_port(endpoint: &str, default_port: &str) -> Option<(String, String)> {
    match net::split_host_port(endpoint) {
        Err(error) if error.to_string().contains("missing port in address") => {
            Some((endpoint.to_string(), default_port.to_string()))
        }
        Err(_) => None,
        Ok((host, port)) => Some((host.to_string(), port.to_string())),
    }
}

// isPublicDomainIP - an address which is neither loopback nor localhost.
fn is_public_domain_ip(host: &str) -> bool {
    !host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) && host != "localhost"
}

// UpdateDomainIPs - hands the public addresses (`ip:port`) of the endpoint hosts, and of the IPs a host name resolves to,
// to the server: a host that is neither an address nor resolvable is left out.
pub fn update_domain_i_ps(end_points: set::StringSet, server: &EndpointCtx) {
    let mut domain_ips = set::new_string_set();
    for endpoint in end_points.to_slice() {
        let Some((host, port)) = split_endpoint_host_port(&endpoint, &server.srv_port) else {
            continue;
        };

        let mut hosts = vec![host.clone()];
        if host.parse::<std::net::IpAddr>().is_err() {
            let Ok(i_ps) = get_host_ip(&host) else { continue };
            hosts.extend(i_ps.to_slice());
        }

        for public_host in hosts.iter().filter(|candidate| is_public_domain_ip(candidate)) {
            domain_ips.add_entry(net::join_host_port(public_host, &port));
        }
    }

    (server.set_domain_i_ps)(crate::pkg::set::create_string_set(domain_ips.to_slice()));
}
