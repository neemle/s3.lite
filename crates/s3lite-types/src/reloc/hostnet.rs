//! Host / local-address helpers of the endpoint code: split a `host:port` that must be valid, enumerate the local
//! interface addresses, resolve a host through the process DNS cache, decide whether a host is this machine and validate
//! the `--address` flag. Moved down from the root `cmd::net` stem (W3 relocation R1, `cmd::net` re-exports everything).
//!
//! They live here and not in the kernel because they need the logger (`FatalIf`), the config errors and the S3 client's
//! `StringSet`, all of which sit above the kernel. The pure half (`sortIPs`, `isHostIP`) and the DNS cache are in
//! `s3lite_kernel::domain::kernel::hostaddr`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use s3lite_kernel::domain::kernel::hostaddr::globalDNSCache;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logger::internal::logger;
use s3lite_s3client::pkg::set;
use std::net::IpAddr;

// IPv4 addresses of localhost.
pub static localIP4: Lazy<set::StringSet> = Lazy::new(|| mustGetLocalIP4());

// IPv6 addresses of localhost.
pub static localIP6: Lazy<set::StringSet> = Lazy::new(|| mustGetLocalIP6());

// List of all local loopback addresses.
pub static localLoopbacks: Lazy<set::StringSet> = Lazy::new(|| mustGetLocalLoopbacks());

/// mustSplitHostPort is a wrapper to net.SplitHostPort() where error is assumed to be a fatal.
pub fn mustSplitHostPort(hostPort: &str) -> (String, String) {
    let xh = match xnet::ParseHost(hostPort) {
        Ok(xh) => xh,
        Err(err) => {
            logger::FatalIf(Some(&err), &format!("Unable to split host port {}", hostPort), &[]);
            unreachable!()
        }
    };
    (xh.Name.clone(), xh.Port.String())
}

/// mustGetLocalIPs returns IPs of local interface
// TODO(port): uses the `if-addrs` crate for net.Interfaces()/Addrs().
pub fn mustGetLocalIPs() -> Vec<IpAddr> {
    let mut ipList: Vec<IpAddr> = Vec::new();
    let ifs = match if_addrs::get_if_addrs() {
        Ok(ifs) => {
            logger::FatalIf(None::<Error>, "Unable to get IP addresses of this host", &[]);
            ifs
        }
        Err(err) => {
            let err: Error = err.into();
            logger::FatalIf(Some(&err), "Unable to get IP addresses of this host", &[]);
            Vec::new()
        }
    };

    for interf in ifs {
        // runtime.GOOS == "windows" && interf.Flags&net.FlagUp == 0
        // TODO(compile): if_addrs 0.13 does not expose the interface operational status (net.FlagUp).

        let ip: IpAddr = interf.ip();

        ipList.push(ip);
    }

    ipList
}

pub fn mustGetLocalLoopbacks() -> set::StringSet {
    let mut ipList = set::NewStringSet();
    for ip in mustGetLocalIPs() {
        if ip.is_loopback() {
            ipList.Add(&ip.to_string());
        }
    }
    ipList
}

/// mustGetLocalIP4 returns IPv4 addresses of localhost.  It panics on error.
pub fn mustGetLocalIP4() -> set::StringSet {
    let mut ipList = set::NewStringSet();
    for ip in mustGetLocalIPs() {
        if ip.is_ipv4() {
            ipList.Add(&ip.to_string());
        }
    }
    ipList
}

/// mustGetLocalIP6 returns IPv6 addresses of localhost.  It panics on error.
pub fn mustGetLocalIP6() -> set::StringSet {
    let mut ipList = set::NewStringSet();
    for ip in mustGetLocalIPs() {
        if !ip.is_ipv4() {
            ipList.Add(&ip.to_string());
        }
    }
    ipList
}

/// getHostIP returns IP address of given host.
pub fn getHostIP(host: &str) -> Result<set::StringSet> {
    let addrs = s3lite_gostd::vendor::util::block_on(globalDNSCache.LookupHost(&GlobalContext, host))?;

    let mut ipList = set::NewStringSet();
    for addr in addrs {
        ipList.Add(&addr);
    }

    Ok(ipList)
}

/// isLocalHost - checks if the given parameter
/// correspond to one of the local IP of the
/// current machine
pub fn isLocalHost(host: &str, port: &str, localPort: &str) -> Result<bool> {
    let mut hostIPs = getHostIP(host)?;

    let mut nonInterIPV4s = mustGetLocalIP4().Intersection(&hostIPs);
    if nonInterIPV4s.IsEmpty() {
        hostIPs = hostIPs.ApplyFunc(|ip: &str| -> String {
            if ip.parse::<IpAddr>().map(|i| i.is_loopback()).unwrap_or(false) {
                // Any loopback IP which is not 127.0.0.1
                // convert it to check for intersections.
                return "127.0.0.1".to_string();
            }
            ip.to_string()
        });
        nonInterIPV4s = mustGetLocalIP4().Intersection(&hostIPs);
    }
    let nonInterIPV6s = mustGetLocalIP6().Intersection(&hostIPs);

    // If intersection of two IP sets is not empty, then the host is localhost.
    let isLocalv4 = !nonInterIPV4s.IsEmpty();
    let isLocalv6 = !nonInterIPV6s.IsEmpty();
    if port != "" {
        return Ok((isLocalv4 || isLocalv6) && (port == localPort));
    }
    Ok(isLocalv4 || isLocalv6)
}

/// CheckLocalServerAddr - checks if serverAddr is valid and local host.
pub fn CheckLocalServerAddr(serverAddr: &str) -> Result<()> {
    let host = match xnet::ParseHost(serverAddr) {
        Ok(host) => host,
        Err(err) => return Err(config::ErrInvalidAddressFlag(Some(&err)).into()),
    };

    // 0.0.0.0 is a wildcard address and refers to local network
    // addresses. I.e, 0.0.0.0:9000 like ":9000" refers to port
    // 9000 on localhost.
    if host.Name != "" && host.Name != "0.0.0.0" && host.Name != "::" {
        let localHost = isLocalHost(&host.Name, &host.Port.String(), &host.Port.String())?;
        if !localHost {
            return Err(config::ErrInvalidAddressFlag(None).Msg("host in server address should be this server").into());
        }
    }

    Ok(())
}
