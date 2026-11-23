use anyhow::Result;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use crate::pkg::ldap::dns_srv::lookup_srv::{default_search, ensure_rooted, join_host_port53};

/// DnsConf - the parts of /etc/resolv.conf the resolver uses.
#[derive(Clone, Debug)]
pub struct DnsConf {
    pub servers: Vec<String>,
    pub search: Vec<String>,
    pub ndots: usize,
    pub timeout: Duration,
    pub attempts: usize,
}

impl DnsConf {
/// parse - dnsReadConfig of the contents of a resolv.conf (defaults: 127.0.0.1:53 and [::1]:53, ndots 1, 5s, 2 attempts).
    pub fn parse(text: &str, hostname: &str) -> DnsConf {
        let mut config = DnsConf { servers: Vec::new(), search: Vec::new(), ndots: 1, timeout: Duration::from_secs(5), attempts: 2 };
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.first().copied() {
                Some("nameserver") if f.len() > 1 && config.servers.len() < 3 => config.servers.push(join_host_port53(f[1])),
                Some("domain") if f.len() > 1 => config.search = vec![ensure_rooted(f[1])],
                Some("search") => config.search = f[1..].iter().map(|name| ensure_rooted(name)).collect(),
                Some("options") => config.options(&f[1..]),
                _ => {}
            }
        }
        if config.servers.is_empty() {
            config.servers = vec!["127.0.0.1:53".to_string(), "[::1]:53".to_string()];
        }
        if config.search.is_empty() {
            config.search = default_search(hostname);
        }
        config
    }

fn options(&mut self, opts: &[&str]) {
        for option in opts {
            if let Some(n) = option.strip_prefix("ndots:") {
                self.ndots = n.parse::<usize>().unwrap_or(1).min(15);
            } else if let Some(n) = option.strip_prefix("timeout:") {
                self.timeout = Duration::from_secs(n.parse::<u64>().unwrap_or(5).clamp(1, 30));
            } else if let Some(n) = option.strip_prefix("attempts:") {
                self.attempts = n.parse::<usize>().unwrap_or(2).max(1);
            }
        }
    }

/// nameList - the fully qualified names to try, in order (dnsConfig.nameList).
    pub fn name_list(&self, name: &str) -> Vec<String> {
        let length = name.len();
        let rooted = name.ends_with('.');
        if length > 254 || (length == 254 && !rooted) {
            return Vec::new();
        }
        if rooted {
            return vec![name.to_string()];
        }
        let has_ndots = name.matches('.').count() >= self.ndots;
        let name = format!("{}.", name);
        let mut names = Vec::new();
        if has_ndots {
            names.push(name.clone());
        }
        for suffix in &self.search {
            let fqdn = format!("{}{}", name, suffix);
            if fqdn.len() <= 254 {
                names.push(fqdn);
            }
        }
        if !has_ndots {
            names.push(name);
        }
        names
    }
}
