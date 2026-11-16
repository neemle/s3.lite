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

// Pure host/IP helpers (moved down into the kernel `hostaddr`, W3 relocation R1).
pub use crate::domain::kernel::hostaddr::{ipTo4, isHostIP, sortIPs};
// Local-address helpers (moved down into s3lite-types, W3 relocation R1).
pub use s3lite_types::reloc::hostnet::*;

pub fn getConsoleEndpoints(app: &AppState) -> Vec<String> {
    if let Some(u) = app.cfg.browser_redirect_url.read().as_ref() {
        return vec![u.String()];
    }
    let ipList: Vec<String>;
    if app.rt.srv_console_host.read().as_str() == "" {
        let mut l = sortIPs(localIP4.ToSlice());
        l.extend(localIP6.ToSlice());
        ipList = l;
    } else {
        ipList = vec![app.rt.srv_console_host.read().clone()];
    }

    let mut consoleEndpoints: Vec<String> = Vec::with_capacity(ipList.len());
    for ip in &ipList {
        consoleEndpoints.push(getURLScheme(app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &app.rt.srv_console_port.read()));
    }

    consoleEndpoints
}

pub fn getAPIEndpoints(app: &AppState) -> Vec<String> {
    if app.rt.srv_endpoint.read().as_str() != "" {
        return vec![app.rt.srv_endpoint.read().clone()];
    }
    let ipList: Vec<String>;
    if app.rt.srv_host.read().as_str() == "" {
        let mut l = sortIPs(localIP4.ToSlice());
        l.extend(localIP6.ToSlice());
        ipList = l;
    } else {
        ipList = vec![app.rt.srv_host.read().clone()];
    }

    let mut apiEndpoints: Vec<String> = Vec::with_capacity(ipList.len());
    for ip in &ipList {
        apiEndpoints.push(getURLScheme(app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst)) + "://" + &net::join_host_port(ip, &app.rt.srv_port.read()));
    }

    apiEndpoints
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
