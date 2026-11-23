//! Host / local-address helpers of the endpoint code: split a `host:port` that must be valid, enumerate the local
//! interface addresses, resolve a host through the process DNS cache, decide whether a host is this machine and validate
//! the `--address` flag. Moved down from the root `cmd::net` stem (W3 relocation R1, `cmd::net` re-exports everything).
//!
//! They live here and not in the kernel because they need the logger (`FatalIf`), the config errors and the S3 client's
//! `StringSet`, all of which sit above the kernel. The pure half (`sortIPs`, `isHostIP`) and the DNS cache are in
//! `s3lite_kernel::domain::kernel::hostaddr`.
#![warn(unused_must_use)]
use crate::prelude::{Error, Result};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::hostaddr::GLOBAL_DNS_CACHE;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logger::internal::logger;
use s3lite_s3client::pkg::set;
use std::net::IpAddr;

// IPv4 addresses of localhost.
pub static LOCAL_IP4: LazyLock<set::StringSet> = LazyLock::new(must_get_local_ip4);

// IPv6 addresses of localhost.
pub static LOCAL_IP6: LazyLock<set::StringSet> = LazyLock::new(must_get_local_ip6);

// List of all local loopback addresses.
pub static LOCAL_LOOPBACKS: LazyLock<set::StringSet> = LazyLock::new(must_get_local_loopbacks);

/// mustSplitHostPort is a wrapper to net.SplitHostPort() where error is assumed to be a fatal.
pub fn must_split_host_port(host_port: &str) -> (String, String) {
    match xnet::parse_host(host_port) {
        Ok(host) => (host.name.clone(), host.port.string()),
        Err(error) => {
            logger::fatal_if(Some(&error), format!("Unable to split host port {}", host_port), &[]);
            (String::new(), String::new())
        }
    }
}

/// mustGetLocalIPs returns IPs of local interface
// TODO(port): uses the `if-addrs` crate for net.Interfaces()/Addrs().
pub(crate) fn must_get_local_i_ps() -> Vec<IpAddr> {
    local_ips_or_fatal(if_addrs::get_if_addrs().map(|interfaces| interfaces.iter().map(if_addrs::Interface::ip).collect()))
}

// The addresses of the local interfaces; a failed enumeration is fatal.
pub(crate) fn local_ips_or_fatal(ips: std::io::Result<Vec<IpAddr>>) -> Vec<IpAddr> {
    ips.unwrap_or_else(|err| {
        let err: Error = err.into();
        logger::fatal_if(Some(&err), "Unable to get IP addresses of this host", &[]);
        Vec::new()
    })
}

pub(crate) fn must_get_local_loopbacks() -> set::StringSet {
    let mut ip_list = set::new_string_set();
    for ip in must_get_local_i_ps() {
        if ip.is_loopback() {
            ip_list.add_entry(ip.to_string());
        }
    }
    ip_list
}

/// mustGetLocalIP4 returns IPv4 addresses of localhost.  It panics on error.
pub fn must_get_local_ip4() -> set::StringSet {
    let mut ip_list = set::new_string_set();
    for ip in must_get_local_i_ps() {
        if ip.is_ipv4() {
            ip_list.add_entry(ip.to_string());
        }
    }
    ip_list
}

/// mustGetLocalIP6 returns IPv6 addresses of localhost.  It panics on error.
pub(crate) fn must_get_local_ip6() -> set::StringSet {
    let mut ip_list = set::new_string_set();
    for ip in must_get_local_i_ps() {
        if !ip.is_ipv4() {
            ip_list.add_entry(ip.to_string());
        }
    }
    ip_list
}

/// getHostIP returns IP address of given host.
pub fn get_host_ip(host: &str) -> Result<set::StringSet> {
    let addrs = s3lite_rt::block_on(GLOBAL_DNS_CACHE.lookup_host(host))?;

    let mut ip_list = set::new_string_set();
    for address in addrs {
        ip_list.add_entry(&address);
    }

    Ok(ip_list)
}

/// isLocalHost - checks if the given parameter
/// correspond to one of the local IP of the
/// current machine
pub fn is_local_host(host: &str, port: &str, local_port: &str) -> Result<bool> {
    let host_i_ps = get_host_ip(host)?;
    Ok(is_local_address(host_i_ps, &must_get_local_ip4(), &must_get_local_ip6(), port, local_port))
}

// Whether addresses of a host belong to this machine (`local_ip4`, `local_ip6` are the addresses of its interfaces); with
// a port, that port has to be the local one too.
pub(crate) fn is_local_address(mut host_i_ps: set::StringSet, local_ip4: &set::StringSet, local_ip6: &set::StringSet, port: &str, local_port: &str) -> bool {
    let mut non_inter_ipv4s = local_ip4.intersection(&host_i_ps);
    if non_inter_ipv4s.is_blank() {
        host_i_ps = host_i_ps.apply_func(|ip: &str| -> String {
            if ip.parse::<IpAddr>().is_ok_and(|address| address.is_loopback()) {
                // Any loopback IP which is not 127.0.0.1
                // convert it to check for intersections.
                return "127.0.0.1".to_string();
            }
            ip.to_string()
        });
        non_inter_ipv4s = local_ip4.intersection(&host_i_ps);
    }
    let non_inter_ipv6s = local_ip6.intersection(&host_i_ps);

    // If intersection of two IP sets is not empty, then the host is localhost.
    let is_local = !non_inter_ipv4s.is_blank() || !non_inter_ipv6s.is_blank();
    is_local && (port == "" || port == local_port)
}

/// CheckLocalServerAddr - checks if serverAddr is valid and local host.
pub fn check_local_server_addr(server_addr: &str) -> Result<xnet::Host> {
    let host = match xnet::parse_host(server_addr) {
        Ok(host) => host,
        Err(error) => return Err(config::err_invalid_address_flag(Some(&error)).into()),
    };

    // 0.0.0.0 is a wildcard address and refers to local network
    // addresses. I.e, 0.0.0.0:9000 like ":9000" refers to port
    // 9000 on localhost.
    if host.name != "" && host.name != "0.0.0.0" && host.name != "::" {
        let local_host = is_local_host(&host.name, &host.port.string(), &host.port.string())?;
        if !local_host {
            return Err(config::err_invalid_address_flag(None).msg("host in server address should be this server").into());
        }
    }

    Ok(host)
}
