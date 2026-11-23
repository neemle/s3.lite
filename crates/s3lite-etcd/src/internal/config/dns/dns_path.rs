//! PORT OF go-src/internal/config/dns/dns_path.go (57 lines)
#![warn(unused_must_use)]
use crate::internal::config::dns::etcd_dns::ETCD_PATH_SEPARATOR;
use base64::Engine as _;

// ---- helpers standing in for Go stdlib / github.com/miekg/dns (not present in Cargo.toml) ----

// Go path.Clean of an absolute path: empty and `.` segments go, `..` removes the segment before it (at the root it goes nowhere).
fn clean_absolute_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    format!("/{}", segments.join("/"))
}

// miekg/dns IsFqdn
fn dns_is_fqdn(text: &str) -> bool {
    if !text.ends_with('.') {
        return false;
    }
    let bytes = text.as_bytes();
    let mut n = 0;
    let mut i = bytes.len() - 1;
    while i > 0 && bytes[i - 1] == b'\\' {
        n += 1;
        i -= 1;
    }
    n % 2 == 0
}

// miekg/dns SplitDomainName
fn dns_split_domain_name(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let body: &str = if dns_is_fqdn(text) { &text[..text.len() - 1] } else { text };
    if body.is_empty() {
        return Vec::new();
    }
    let bytes = body.as_bytes();
    let mut labels: Vec<String> = Vec::new();
    let mut begin = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'.' {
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
pub fn msg_path(text: &str, prefix: &str) -> String {
    let mut labels = dns_split_domain_name(text);
    labels.reverse();
    clean_absolute_path(&format!("{ETCD_PATH_SEPARATOR}{prefix}{ETCD_PATH_SEPARATOR}{}", labels.join(ETCD_PATH_SEPARATOR)))
}

// msgUnPath converts a etcd path to domainName.
pub fn msg_un_path(text: &str) -> String {
    let mut ks: Vec<&str> = text.trim_matches(|character| ETCD_PATH_SEPARATOR.contains(character)).split(ETCD_PATH_SEPARATOR).collect();
    ks.reverse();
    ks.join(".")
}
