use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port::Port;
use crate::domain::kernel::net::host::Host;
use crate::domain::kernel::net::constants::HOST_LABEL_REGEXP;

/// ParsePort - parses string into Port
pub fn parse_port(text: &str) -> Result<Port> {
    if text == "https" {
        return Ok(Port(443));
    } else if text == "http" {
        return Ok(Port(80));
    }
    let i: i64 = match text.parse::<i64>() {
        Ok(i) => i,
        Err(_) => return Err(anyhow!("invalid port number")),
    };
    if !(0..=65535).contains(&i) {
        return Err(anyhow!("port must be between 0 to 65535"));
    }
    Ok(Port(i as u16))
}

/// GetFreePort gets a free port from the operating system.
pub fn get_free_port() -> Result<Port> {
    free_port_on("127.0.0.1:0")
}

// freePortOn binds `addr` and reports the port the OS picked.
pub(super) fn free_port_on(address: &str) -> Result<Port> {
    let bound = std::net::TcpListener::bind(address).and_then(|listener| listener.local_addr());
    bound.map(|address| Port(address.port())).map_err(anyhow::Error::from)
}

// ------------------------------------------------------------------------------------------------
// Go net.SplitHostPort / JoinHostPort
// ------------------------------------------------------------------------------------------------

/// SplitHostPort splits "host:port", "host%zone:port", "[host]:port" or "[host%zone]:port" into host and port; see
/// `split_host_port` (this is the owning, anyhow flavoured wrapper kept for the Go-named call sites).
pub fn split_host_and_port(hostport: &str) -> Result<(String, String)> {
    let (host, port) = split_host_port(hostport)?;
    Ok((host.to_string(), port.to_string()))
}

/// JoinHostPort combines host and port into "host:port" (an IPv6 host gets brackets); see `join_host_port`.
pub fn join_host_and_port(host: &str, port: &str) -> String {
    join_host_port(host, port)
}

// isValidHost: the closure of ParseHost in pkg. `host` has the %zone suffix already removed.
pub(super) fn is_valid_host(host: &str) -> bool {
    if host.is_empty() {
        return true;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    // host is not a valid IPv4 or IPv6 address; host may be a hostname
    // refer https://en.wikipedia.org/wiki/Hostname#Restrictions_on_valid_host_names
    if host.len() > 253 {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    for (i, label) in labels.iter().enumerate() {
        if i + 1 == labels.len() && label.is_empty() {
            // Allow only `.` at the end of the FQDN such as 'test.example.com.' should be
            // treated similar to 'test.example.com'
            continue;
        }
        if label.len() < 1 || label.len() > 63 {
            return false;
        }
        if !HOST_LABEL_REGEXP.is_match(label) {
            return false;
        }
    }
    true
}

fn trim_i_pv6(host: &str) -> Result<String> {
    // `missing ']' in host` error is already handled in `SplitHostPort`
    if host.ends_with(']') {
        if !host.starts_with('[') {
            return Err(anyhow!("missing '[' in host"));
        }
        return Ok(host[1..host.len() - 1].to_string());
    }
    Ok(host.to_string())
}

/// ParseHost - parses string into Host
pub fn parse_host(text: &str) -> Result<Host> {
    if text.is_empty() {
        return Err(anyhow!("invalid argument"));
    }
    let (mut host, port) = match split_host_and_port(text) {
        Err(error) if error.to_string().contains("missing port in address") => (text.to_string(), None),
        Err(error) => return Err(error),
        Ok((host, port_str)) => (host, Some(parse_port(&port_str)?)),
    };
    if !host.is_empty() {
        host = trim_i_pv6(&host)?;
    }
    // IPv6 requires a link-local address on every network interface.
    // `%interface` should be preserved.
    let mut trimmed_host = host.as_str();
    if let Some(i) = trimmed_host.rfind('%') {
        // `%interface` can be skipped for validity check though.
        trimmed_host = &trimmed_host[..i];
    }
    if !is_valid_host(trimmed_host) {
        return Err(anyhow!("invalid hostname"));
    }
    Ok(Host {
        name: host,
        port: port.unwrap_or(Port(0)),
        is_port_set: port.is_some(),
    })
}

/// MustParseHost - parses given string to Host, panics on error.
pub fn must_parse_host(text: &str) -> Host {
    parse_host(text).unwrap_or_else(|element| panic!("{}", element))
}

pub(super) fn should_escape_path(byte: u8) -> bool {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
        return false;
    }
    !matches!(byte, b'$' | b'&' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'@')
}

pub(super) fn escape_bytes(text: &str, should: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if should(byte) {
            out.push_str(&format!("%{:02X}", byte));
        } else {
            out.push(byte as char);
        }
    }
    out
}

pub(super) fn escape_user(text: &str) -> String {
    escape_bytes(text, |byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            return false;
        }
        !matches!(byte, b'$' | b'&' | b'+' | b',' | b';' | b'=')
    })
}

pub(super) fn escape_host(text: &str) -> String {
    escape_bytes(text, |byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            return false;
        }
        // host chars allowed unescaped: sub-delims, ':', '[', ']', '<', '>', '"'
        !matches!(
            byte,
            b'!' | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'['
                | b']'
                | b'<'
                | b'>'
                | b'"'
        )
    })
}

pub(super) fn escape_fragment(text: &str) -> String {
    escape_bytes(text, |byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            return false;
        }
        !matches!(
            byte,
            b'$' | b'&' | b'+' | b',' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'!' | b'(' | b')' | b'*'
        )
    })
}

pub(super) fn valid_encoded(text: &str) -> bool {
    // allowed chars in an already encoded path
    for &byte in text.as_bytes() {
        match byte {
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':' | b'@' => {}
            b'[' | b']' => {}
            b'%' => {}
            _ => {
                if should_escape_path(byte) {
                    return false;
                }
            }
        }
    }
    true
}

pub(super) fn valid_optional_port(port: &str) -> bool {
    if port.is_empty() {
        return true;
    }
    if !port.starts_with(':') {
        return false;
    }
    port[1..].bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn split_host_port_loose(host_port: &str) -> (String, String) {
    let mut host = host_port.to_string();
    let mut port = String::new();
    if let Some(colon) = host_port.rfind(':')
        && valid_optional_port(&host_port[colon..]) {
            host = host_port[..colon].to_string();
            port = host_port[colon + 1..].to_string();
        }
    if host.starts_with('[') && host.ends_with(']') {
        host = host[1..host.len() - 1].to_string();
    }
    (host, port)
}
