//! PORT OF go-src/internal/config/dns/dns_path.go (57 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// ---- helpers standing in for Go stdlib / github.com/miekg/dns (not present in Cargo.toml) ----

// Go path.Clean (lexical).
fn path_Clean(p: &str) -> String {
    if p == "" {
        return ".".to_string();
    }
    let rooted = p.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = out.last() {
                    if *last != ".." {
                        out.pop();
                        continue;
                    }
                }
                if !rooted {
                    out.push("..");
                }
            }
            s => out.push(s),
        }
    }
    let joined = out.join("/");
    if rooted {
        format!("/{}", joined)
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

// Go path.Join
fn path_Join(elems: &[String]) -> String {
    let non_empty: Vec<&str> = elems.iter().map(|s| s.as_str()).filter(|s| !s.is_empty()).collect();
    if non_empty.is_empty() {
        return String::new();
    }
    path_Clean(&non_empty.join("/"))
}

// miekg/dns IsFqdn
fn dns_IsFqdn(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b[b.len() - 1] != b'.' {
        return false;
    }
    let mut n = 0;
    let mut i = b.len() - 1;
    while i > 0 && b[i - 1] == b'\\' {
        n += 1;
        i -= 1;
    }
    n % 2 == 0
}

// miekg/dns Fqdn
fn dns_Fqdn(s: &str) -> String {
    if dns_IsFqdn(s) {
        return s.to_string();
    }
    format!("{}.", s)
}

// miekg/dns SplitDomainName
fn dns_SplitDomainName(s: &str) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    let body: &str = if dns_IsFqdn(s) { &s[..s.len() - 1] } else { s };
    if body.is_empty() {
        return Vec::new();
    }
    let b = body.as_bytes();
    let mut labels: Vec<String> = Vec::new();
    let mut begin = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == b'.' {
            labels.push(body[begin..i].to_string());
            begin = i + 1;
        }
        i += 1;
    }
    labels.push(body[begin..].to_string());
    labels
}

// msgPath converts a domainname to an etcd path. If s looks like service.staging.skydns.local.,
// the resulting key will be /skydns/local/skydns/staging/service .
pub fn msgPath(s: &str, prefix: &str) -> String {
    let mut l = dns_SplitDomainName(s);
    l.reverse();
    let mut elems: Vec<String> = vec![etcdPathSeparator.to_string() + prefix + etcdPathSeparator];
    elems.extend(l);
    path_Join(&elems)
}

// dnsJoin joins labels to form a fully qualified domain name. If the last label is
// the root label it is ignored. Not other syntax checks are performed.
pub fn dnsJoin(labels: &[&str]) -> String {
    if labels.len() == 0 {
        return "".to_string();
    }
    let ll = labels.len();
    if labels[ll - 1] == "." {
        return labels[..ll - 1].join(".") + ".";
    }
    dns_Fqdn(&labels.join("."))
}

// msgUnPath converts a etcd path to domainName.
pub fn msgUnPath(s: &str) -> String {
    let mut ks: Vec<&str> = s.trim_matches(|c| etcdPathSeparator.contains(c)).split(etcdPathSeparator).collect();
    ks.reverse();
    ks.join(".")
}
