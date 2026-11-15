//! PORT OF go-src/cmd/net.go (379 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::config;
use crate::internal::logger;
use crate::s3_client::pkg::set;
use crate::pkg::net as xnet;
use crate::domain::kernel::net;
use crate::vendor::net_url as url;
use once_cell::sync::Lazy;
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
    let addrs = crate::vendor::util::block_on(globalDNSCache.LookupHost(&GlobalContext, host))?;

    let mut ipList = set::NewStringSet();
    for addr in addrs {
        ipList.Add(&addr);
    }

    Ok(ipList)
}

// To4 - returns the 4 byte form of an IPv4 (or IPv4-mapped) address.
fn ipTo4(ip: &IpAddr) -> Option<[u8; 4]> {
    match ip {
        IpAddr::V4(v4) => Some(v4.octets()),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(|v| v.octets()),
    }
}

/// sortIPs - sort ips based on higher octets.
/// The logic to sort by last octet is implemented to
/// prefer CIDRs with higher octets, this in-turn skips the
/// localhost/loopback address to be not preferred as the
/// first ip on the list. Subsequently this list helps us print
/// a user friendly message with appropriate values.
pub fn sortIPs(ipList: Vec<String>) -> Vec<String> {
    if ipList.len() == 1 {
        return ipList;
    }

    let mut ipV4s: Vec<IpAddr> = Vec::new();
    let mut nonIPs: Vec<String> = Vec::new();
    for ip in &ipList {
        let nip = ip.parse::<IpAddr>().ok();
        if let Some(nip) = nip {
            ipV4s.push(nip);
        } else {
            nonIPs.push(ip.clone());
        }
    }

    // sort.Slice less function
    let less = |a: &IpAddr, b: &IpAddr| -> bool {
        // This case is needed when all ips in the list
        // have same last octets, Following just ensures that
        // 127.0.0.1 is moved to the end of the list.
        if a.is_loopback() {
            return false;
        }
        if b.is_loopback() {
            return true;
        }
        ipTo4(a).unwrap()[3] > ipTo4(b).unwrap()[3]
    };
    ipV4s.sort_by(|a, b| {
        if less(a, b) {
            std::cmp::Ordering::Less
        } else if less(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });

    let mut ips: Vec<String> = Vec::new();
    for ip in &ipV4s {
        ips.push(ip.to_string());
    }

    let mut out = nonIPs;
    out.extend(ips);
    out
}

pub fn getConsoleEndpoints() -> Vec<String> {
    if let Some(u) = globalBrowserRedirectURL.read().as_ref() {
        return vec![u.String()];
    }
    let ipList: Vec<String>;
    if globalSrvConsoleHost.read().as_str() == "" {
        let mut l = sortIPs(localIP4.ToSlice());
        l.extend(localIP6.ToSlice());
        ipList = l;
    } else {
        ipList = vec![globalSrvConsoleHost.read().clone()];
    }

    let mut consoleEndpoints: Vec<String> = Vec::with_capacity(ipList.len());
    for ip in &ipList {
        consoleEndpoints.push(getURLScheme(globalIsTLS.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &globalSrvConsolePort.read()));
    }

    consoleEndpoints
}

pub fn getAPIEndpoints() -> Vec<String> {
    if globalSrvEndpoint.read().as_str() != "" {
        return vec![globalSrvEndpoint.read().clone()];
    }
    let ipList: Vec<String>;
    if globalSrvHost.read().as_str() == "" {
        let mut l = sortIPs(localIP4.ToSlice());
        l.extend(localIP6.ToSlice());
        ipList = l;
    } else {
        ipList = vec![globalSrvHost.read().clone()];
    }

    let mut apiEndpoints: Vec<String> = Vec::with_capacity(ipList.len());
    for ip in &ipList {
        apiEndpoints.push(getURLScheme(globalIsTLS.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &globalSrvPort.read()));
    }

    apiEndpoints
}

/// isHostIP - helper for validating if the provided arg is an ip address.
pub fn isHostIP(ipAddress: &str) -> bool {
    let mut host = match net::split_host_port(ipAddress) {
        Ok((host, _)) => host.to_string(),
        Err(_) => ipAddress.to_string(),
    };
    // Strip off IPv6 zone information.
    if let Some(i) = host.find("%") {
        host = host[..i].to_string();
    }
    host.parse::<IpAddr>().is_ok()
}

/// extractHostPort - extracts host/port from many address formats
/// such as, ":9000", "localhost:9000", "http://localhost:9000/"
pub fn extractHostPort(hostAddr: &str) -> Result<(String, String)> {
    let mut addr: String;
    let mut scheme: String;
    let mut hostAddr = hostAddr.to_string();

    if hostAddr == "" {
        return Err(anyhow!("unable to process empty address"));
    }

    // Simplify the work of url.Parse() and always send a url with
    if !hostAddr.starts_with("http://") && !hostAddr.starts_with("https://") {
        hostAddr = "//".to_string() + &hostAddr;
    }

    // Parse address to extract host and scheme field
    let u = url::Parse(&hostAddr)?;

    addr = u.Host.clone();
    scheme = u.Scheme.clone();

    // Use the given parameter again if url.Parse()
    // didn't return any useful result.
    if addr == "" {
        addr = hostAddr.clone();
        scheme = "http".to_string();
    }

    // At this point, addr can be one of the following form:
    //	":9000"
    //	"localhost:9000"
    //	"localhost" <- in this case, we check for scheme

    let host: String;
    let port: String;
    match net::split_host_port(&addr) {
        Ok((h, p)) => {
            host = h.to_string();
            port = p.to_string();
        }
        Err(err) => {
            if !err.to_string().contains("missing port in address") {
                return Err(err.into());
            }

            host = addr.clone();

            match scheme.as_str() {
                "https" => {
                    port = "443".to_string();
                }
                "http" => {
                    port = "80".to_string();
                }
                _ => {
                    return Err(anyhow!("unable to guess port from scheme"));
                }
            }
        }
    }

    Ok((host, port))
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

/// sameLocalAddrs - returns true if two addresses, even with different
/// formats, point to the same machine, e.g:
///
///	':9000' and 'http://localhost:9000/' will return true
pub fn sameLocalAddrs(addr1: &str, addr2: &str) -> Result<bool> {
    // Extract host & port from given parameters
    let (host1, port1) = extractHostPort(addr1)?;
    let (host2, port2) = extractHostPort(addr2)?;

    let addr1Local: bool;
    let addr2Local: bool;

    if host1 == "" {
        // If empty host means it is localhost
        addr1Local = true;
    } else {
        // Host not empty, check if it is local
        addr1Local = isLocalHost(&host1, &port1, &port1)?;
    }

    if host2 == "" {
        // If empty host means it is localhost
        addr2Local = true;
    } else {
        // Host not empty, check if it is local
        addr2Local = isLocalHost(&host2, &port2, &port2)?;
    }

    // If both of addresses point to the same machine, check if
    // have the same port
    if addr1Local && addr2Local {
        if port1 == port2 {
            return Ok(true);
        }
    }
    Ok(false)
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
