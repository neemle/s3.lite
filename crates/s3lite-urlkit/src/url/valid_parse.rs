use crate::escape::{Mode, escape, should_escape, unescape};
use crate::values::{Values, parse_query_partial};
use anyhow::{Result, anyhow};
use std::fmt;
use crate::url::userinfo::Userinfo;
use crate::url::url::URL;

fn get_scheme(raw: &str) -> Result<(&str, &str), String> {
    for (i, character) in raw.char_indices() {
        match character {
            'a'..='z' | 'A'..='Z' => {}
            '0'..='9' | '+' | '-' | '.' if i > 0 => {}
            ':' if i == 0 => return Err("missing protocol scheme".to_string()),
            ':' => return Ok((&raw[..i], &raw[i + 1..])),
            _ => return Ok(("", raw)),
        }
    }
    Ok(("", raw))
}

fn valid_optional_port(port: &str) -> bool {
    port.is_empty() || port.strip_prefix(':').is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
}

fn valid_userinfo(text: &str) -> bool {
    text.chars().all(|character| character.is_ascii_alphanumeric() || "-._:~!$&'()*+,;=%@".contains(character))
}

fn parse_host(host: &str) -> Result<String, String> {
    let esc = |text: &str, mode: Mode| unescape(text, mode).map_err(|error| error.to_string());
    if let Some(inner) = host.strip_prefix('[') {
        // An IP-Literal (RFC 3986, RFC 6874 zone after "%25").
        let i = inner.rfind(']').ok_or("missing ']' in host")? + 1;
        if !valid_optional_port(&host[i + 1..]) {
            return Err(format!("invalid port {:?} after host", &host[i + 1..]));
        }
        if let Some(zone) = host[..i].find("%25") {
            // `host[i..]` is the closing bracket and a port made of digits: nothing in it needs unescaping.
            return Ok(esc(&host[..zone], Mode::Host)? + &esc(&host[zone..i], Mode::Zone)? + &host[i..]);
        }
    } else if let Some(i) = host.rfind(':')
        && !valid_optional_port(&host[i..]) {
            return Err(format!("invalid port {:?} after host", &host[i..]));
        }
    esc(host, Mode::Host)
}

fn parse_authority(authority: &str) -> Result<(Option<Userinfo>, String), String> {
    let Some(at) = authority.rfind('@') else {
        return Ok((None, parse_host(authority)?));
    };
    let host = parse_host(&authority[at + 1..])?;
    let info = &authority[..at];
    if !valid_userinfo(info) {
        return Err("net/url: invalid userinfo".to_string());
    }
    let un = |text: &str| unescape(text, Mode::UserPassword).map_err(|error| error.to_string());
    let user = match info.split_once(':') {
        None => Userinfo { username: un(info)?, password: None },
        Some((username, password)) => Userinfo { username: un(username)?, password: Some(un(password)?) },
    };
    Ok((Some(user), host))
}

pub(super) fn valid_encoded(text: &str, mode: Mode) -> bool {
    text.bytes().all(|byte| b"!$&'()*+,;=:@[]%".contains(&byte) || !should_escape(byte, mode))
}

pub(super) fn split_host_port(host_port: &str) -> (String, String) {
    let (mut host, mut port) = (host_port, "");
    if let Some(colon) = host_port.rfind(':').filter(|&index| valid_optional_port(&host_port[index..])) {
        (host, port) = (&host_port[..colon], &host_port[colon + 1..]);
    }
    let host = host.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(host);
    (host.to_string(), port.to_string())
}

/// Splits a trailing "?query" off `rest` (a lone trailing '?' is a forced empty query).
fn split_query<'a>(url: &mut URL, rest: &'a str) -> &'a str {
    if rest.ends_with('?') && rest.matches('?').count() == 1 {
        url.force_query = true;
        return &rest[..rest.len() - 1];
    }
    match rest.split_once('?') {
        Some((path, query)) => {
            url.raw_query = query.to_string();
            path
        }
        None => rest,
    }
}

fn check_relative(rest: &str, via_request: bool) -> Result<(), String> {
    if via_request {
        return Err("invalid URI for request".to_string());
    }
    // Avoid confusion with malformed schemes, like cache_object:foo/bar.
    if rest.split('/').next().is_some_and(|segment| segment.contains(':')) {
        return Err("first path segment in URL cannot contain colon".to_string());
    }
    Ok(())
}

/// Parses the "//authority" of `rest` into `u` and returns the path that follows it.
fn split_authority<'a>(url: &mut URL, rest: &'a str, via_request: bool) -> Result<&'a str, String> {
    let net_path = !url.scheme.is_empty() || (!via_request && !rest.starts_with("///"));
    if net_path && rest.starts_with("//") {
        let remainder = &rest[2..];
        let (authority, path) = remainder.split_at(remainder.find('/').unwrap_or(remainder.len()));
        (url.user, url.host) = parse_authority(authority)?;
        return Ok(path);
    }
    url.omit_host = !url.scheme.is_empty() && rest.starts_with('/');
    Ok(rest)
}

fn parse(raw: &str, via_request: bool) -> Result<URL, String> {
    if raw.bytes().any(|byte| byte < b' ' || byte == 0x7f) {
        return Err("net/url: invalid control character in URL".to_string());
    }
    if raw.is_empty() && via_request {
        return Err("empty url".to_string());
    }
    let mut url = URL::default();
    if raw == "*" {
        url.path = "*".to_string();
        return Ok(url);
    }
    let (scheme, rest) = get_scheme(raw)?;
    url.scheme = scheme.to_lowercase();
    let rest = split_query(&mut url, rest);
    if !rest.starts_with('/') {
        if !url.scheme.is_empty() {
            url.opaque = rest.to_string(); // rootless paths are opaque (RFC 3986)
            return Ok(url);
        }
        check_relative(rest, via_request)?;
    }
    let rest = split_authority(&mut url, rest, via_request)?;
    url.set_path(rest)?;
    Ok(url)
}

/// Parse parses a raw URL (or reference); a `#fragment` is split off first.
pub fn parse_text(raw: &str) -> Result<URL> {
    let (location, frag) = raw.split_once('#').unwrap_or((raw, ""));
    let error = |message: String| anyhow!("parse {:?}: {}", location, message);
    let mut url = parse(location, false).map_err(error)?;
    if !frag.is_empty() {
        url.set_fragment(frag).map_err(|error| anyhow!("parse {:?}: {}", raw, error))?;
    }
    Ok(url)
}

/// ParseRequestURI parses a raw URL assumed to come from an HTTP request line.
pub fn parse_request_uri(raw: &str) -> Result<URL> {
    parse(raw, true).map_err(|error| anyhow!("parse {:?}: {}", raw, error))
}
