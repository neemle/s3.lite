use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port_host::{escape_bytes, escape_fragment, join_host_and_port, parse_host, should_escape_path, valid_optional_port};
use crate::domain::kernel::net::err_conn::path_clean;
use crate::domain::kernel::net::userinfo::Userinfo;
use crate::domain::kernel::net::url::URL;

/// ParseQuery parses a URL query string into values (Go url.ParseQuery).
pub fn parse_query(query: &str) -> HashMap<String, Vec<String>> {
    let mut parsed: HashMap<String, Vec<String>> = HashMap::new();
    for kv in query.split('&') {
        if kv.is_empty() || kv.contains(';') {
            continue;
        }
        let (k, value) = match kv.split_once('=') {
            Some((k, value)) => (k, value),
            None => (kv, ""),
        };
        let Ok(k) = super::super::url::query_unescape(k) else {
            continue;
        };
        let Ok(value) = super::super::url::query_unescape(value) else {
            continue;
        };
        parsed.entry(k).or_default().push(value);
    }
    parsed
}

pub(super) fn get_scheme(raw_url: &str) -> Result<(String, String)> {
    let bytes = raw_url.as_bytes();
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' => {}
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                if i == 0 {
                    return Ok((String::new(), raw_url.to_string()));
                }
            }
            b':' => {
                if i == 0 {
                    return Err(anyhow!("missing protocol scheme"));
                }
                return Ok((raw_url[..i].to_string(), raw_url[i + 1..].to_string()));
            }
            _ => {
                // invalid character, so there is no valid scheme
                return Ok((String::new(), raw_url.to_string()));
            }
        }
    }
    Ok((String::new(), raw_url.to_string()))
}

pub(super) fn parse_authority(authority: &str) -> Result<(Option<Userinfo>, String)> {
    let at = authority.rfind('@');
    let host = parse_host_part(&authority[at.map_or(0, |i| i + 1)..])?;
    let Some(at) = at else {
        return Ok((None, host));
    };
    let userinfo = &authority[..at];
    if !valid_userinfo(userinfo) {
        return Err(anyhow!("net/url: invalid userinfo"));
    }
    let (username, password) = match userinfo.split_once(':') {
        None => (userinfo, None),
        Some((username, password)) => (username, Some(password)),
    };
    let username = super::super::url::path_unescape(username)?;
    let password = password.map(super::super::url::path_unescape).transpose()?;
    Ok((Some(Userinfo { username, password }), host))
}

pub(super) fn valid_userinfo(text: &str) -> bool {
    text.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.'
                    | b'_'
                    | b':'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b'%'
                    | b'@'
            )
    })
}

pub(super) fn parse_host_part(host: &str) -> Result<String> {
    if host.starts_with('[') {
        // Parse an IP-Literal in RFC 3986 and RFC 6874.
        let Some(i) = host.rfind(']') else {
            return Err(anyhow!("missing ']' in host"));
        };
        let colon_port = &host[i + 1..];
        if !valid_optional_port(colon_port) {
            return Err(anyhow!("invalid port {:?} after host", colon_port));
        }
        // RFC 6874 zone: "%25" introduces the zone and is decoded to "%" (host and zone are unescaped separately).
        if let Some(zone) = host[..i].find("%25") {
            let host1 = super::super::url::path_unescape(&host[..zone])?;
            let host2 = super::super::url::path_unescape(&host[zone..i])?;
            let host3 = &host[i..]; // "]" and the validated ":digits" suffix: nothing to unescape
            return Ok(format!("{}{}{}", host1, host2, host3));
        }
        return super::super::url::path_unescape(host);
    } else if let Some(i) = host.rfind(':') {
        let colon_port = &host[i..];
        if !valid_optional_port(colon_port) {
            return Err(anyhow!("invalid port {:?} after host", colon_port));
        }
    }
    super::super::url::path_unescape(host)
}

pub(super) fn has_ctl_byte(text: &str) -> bool {
    text.bytes().any(|byte| byte < b' ' || byte == 0x7f)
}

/// url.Parse (Go semantics, without "viaRequest").
pub fn parse_go_url(raw_url: &str) -> Result<URL> {
    // Cut off #frag
    let (url_part, frag) = match raw_url.split_once('#') {
        Some((url_part, f)) => (url_part, f),
        None => (raw_url, ""),
    };
    let mut url = parse_go_url_no_frag(url_part).map_err(|error| anyhow!("parse {:?}: {}", url_part, error))?;
    if frag.is_empty() {
        return Ok(url);
    }
    match super::super::url::path_unescape(frag) {
        Ok(f) => {
            url.fragment = f;
            if escape_fragment(&url.fragment) != frag {
                url.raw_fragment = frag.to_string();
            }
        }
        Err(error) => return Err(anyhow!("parse {:?}: {}", raw_url, error)),
    }
    Ok(url)
}

pub(super) fn parse_go_url_no_frag(raw_url: &str) -> Result<URL> {
    if has_ctl_byte(raw_url) {
        return Err(anyhow!("net/url: invalid control character in URL"));
    }
    let mut url = URL::default();
    if raw_url == "*" {
        url.path = "*".to_string();
        return Ok(url);
    }
    // Split off possible leading "http:", "mailto:", etc.
    let (scheme, mut rest) = get_scheme(raw_url)?;
    url.scheme = scheme.to_lowercase();
    split_query(&mut url, &mut rest);
    if !rest.starts_with('/') {
        if !url.scheme.is_empty() {
            // We consider rootless paths per RFC 3986 as opaque.
            url.opaque = rest;
            return Ok(url);
        }
        // Avoid confusion with malformed schemes, like cache_object:foo/bar.
        let seg = rest.split('/').next().unwrap_or("");
        if seg.contains(':') {
            return Err(anyhow!("first path segment in URL cannot contain colon"));
        }
    }
    split_authority(&mut url, &mut rest)?;
    // Set Path and, optionally, RawPath.
    let path = super::super::url::path_unescape(&rest)?;
    url.path = path;
    if escape_bytes(&url.path, should_escape_path) != rest {
        url.raw_path = rest;
    }
    Ok(url)
}

/// splitQuery - moves the "?query" part of `rest` into the URL.
fn split_query(url: &mut URL, rest: &mut String) {
    if rest.ends_with('?') && rest.matches('?').count() == 1 {
        url.force_query = true;
        rest.pop();
    } else if let Some((before_query, query)) = rest.clone().split_once('?') {
        *rest = before_query.to_string();
        url.raw_query = query.to_string();
    }
}

/// splitAuthority - moves a leading "//authority" of `rest` into the URL (User, Host).
fn split_authority(url: &mut URL, rest: &mut String) -> Result<()> {
    if (!url.scheme.is_empty() || !rest.starts_with("///")) && rest.starts_with("//") {
        let mut authority = rest[2..].to_string();
        *rest = String::new();
        if let Some(i) = authority.find('/') {
            *rest = authority[i..].to_string();
            authority = authority[..i].to_string();
        }
        let (user, host) = parse_authority(&authority)?;
        url.user = user;
        url.host = host;
    } else if !url.scheme.is_empty() {
        // (a scheme without a rooted remainder was returned as opaque above)
        // OmitHost is set to true when rawURL has an empty host (authority).
        url.omit_host = true;
    }
    Ok(())
}

/// ParseURL - parses string into URL.
pub fn parse_url(text: &str) -> Result<URL> {
    let mut uu = parse_go_url(text)?;
    if uu.hostname().is_empty() {
        if !uu.scheme.is_empty() {
            return Err(anyhow!("scheme appears with empty host"));
        }
    } else {
        let mut port_str = uu.port();
        if port_str.is_empty() {
            match uu.scheme.as_str() {
                "http" => port_str = "80".to_string(),
                "https" => port_str = "443".to_string(),
                _ => {}
            }
        }
        parse_host(&join_host_and_port(&uu.hostname(), &port_str))?;
    }
    // Clean path in the URL.
    // Note: path.Clean() is used on purpose, the URL path is always slash separated.
    if !uu.path.is_empty() {
        uu.path = path_clean(&uu.path);
    }
    // path.Clean removes the trailing '/' and converts '//' to '/'.
    if text.ends_with('/') && !uu.path.ends_with('/') {
        uu.path.push('/');
    }
    Ok(uu)
}
