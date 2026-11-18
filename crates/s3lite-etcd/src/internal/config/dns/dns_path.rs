//! PORT OF go-src/internal/config/dns/dns_path.go (57 lines)
#![warn(unused_must_use)]
use super::*;

// ---- helpers standing in for Go stdlib / github.com/miekg/dns (not present in Cargo.toml) ----

// Go path.Clean (lexical).
fn path_clean(path: &str) -> String {
    if path == "" {
        return ".".to_string();
    }
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = out.last()
                    && *last != ".." {
                        out.pop();
                        continue;
                    }
                if !rooted {
                    out.push("..");
                }
            }
            part => out.push(part),
        }
    }
    let joined = out.join("/");
    if rooted {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

// Go path.Join
fn path_join(elems: &[String]) -> String {
    let non_empty: Vec<&str> = elems.iter().map(std::string::String::as_str).filter(|part| !part.is_empty()).collect();
    if non_empty.is_empty() {
        return String::new();
    }
    path_clean(&non_empty.join("/"))
}

// miekg/dns IsFqdn
fn dns_is_fqdn(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes[bytes.len() - 1] != b'.' {
        return false;
    }
    let mut n = 0;
    let mut i = bytes.len() - 1;
    while i > 0 && bytes[i - 1] == b'\\' {
        n += 1;
        i -= 1;
    }
    n % 2 == 0
}

// miekg/dns Fqdn
fn dns_fqdn(text: &str) -> String {
    if dns_is_fqdn(text) {
        return text.to_string();
    }
    format!("{text}.")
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
    let mut elems: Vec<String> = vec![ETCD_PATH_SEPARATOR.to_string() + prefix + ETCD_PATH_SEPARATOR];
    elems.extend(labels);
    path_join(&elems)
}

// dnsJoin joins labels to form a fully qualified domain name. If the last label is
// the root label it is ignored. Not other syntax checks are performed.
pub fn dns_join(labels: &[&str]) -> String {
    if labels.is_empty() {
        return String::new();
    }
    let ll = labels.len();
    if labels[ll - 1] == "." {
        return labels[..ll - 1].join(".") + ".";
    }
    dns_fqdn(&labels.join("."))
}

// msgUnPath converts a etcd path to domainName.
pub fn msg_un_path(text: &str) -> String {
    let mut ks: Vec<&str> = text.trim_matches(|character| ETCD_PATH_SEPARATOR.contains(character)).split(ETCD_PATH_SEPARATOR).collect();
    ks.reverse();
    ks.join(".")
}
