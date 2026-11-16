//! `url.URL`: a URI reference with the fields Go code reads (decoded `Path` plus the `RawPath` hint, `Host` kept as
//! written including the port). It is not `url::Url`: HTTP request targets (`/bucket/key?x`), local drive paths and the
//! S3 object path decoding need relative references and a verbatim `host:port`, which `url::Url` normalises away.
//! Resolving a reference against a base (redirects) is `url::Url::join`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::escape::{escape, should_escape, unescape, Mode};
use crate::values::{ParseQueryPartial, Values};
use anyhow::{anyhow, Result};
use std::fmt;

/// Userinfo is the username and the optional password of a URL.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Userinfo {
    pub username: String,
    pub password: Option<String>,
}

impl fmt::Display for Userinfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&escape(&self.username, Mode::UserPassword))?;
        match &self.password {
            Some(p) => write!(f, ":{}", escape(p, Mode::UserPassword)),
            None => Ok(()),
        }
    }
}

/// A URL represents a parsed URL (technically, a URI reference).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct URL {
    pub Scheme: String,
    pub Opaque: String,         // encoded opaque data
    pub User: Option<Userinfo>, // username and password information
    pub Host: String,           // host or host:port
    pub Path: String,           // decoded path (relative paths may omit the leading slash)
    pub RawPath: String,        // encoded path hint (see EscapedPath)
    pub OmitHost: bool,         // do not emit an empty host (authority)
    pub ForceQuery: bool,       // append a '?' even if RawQuery is empty
    pub RawQuery: String,       // encoded query values, without '?'
    pub Fragment: String,       // fragment, without '#'
    pub RawFragment: String,    // encoded fragment hint (see EscapedFragment)
}

fn get_scheme(raw: &str) -> Result<(&str, &str), String> {
    for (i, c) in raw.char_indices() {
        match c {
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
    port.is_empty() || port.strip_prefix(':').is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_userinfo(s: &str) -> bool {
    s.chars().all(|r| r.is_ascii_alphanumeric() || "-._:~!$&'()*+,;=%@".contains(r))
}

fn parse_host(host: &str) -> Result<String, String> {
    let esc = |s: &str, m: Mode| unescape(s, m).map_err(|e| e.to_string());
    if let Some(inner) = host.strip_prefix('[') {
        // An IP-Literal (RFC 3986, RFC 6874 zone after "%25").
        let i = inner.rfind(']').ok_or("missing ']' in host")? + 1;
        if !valid_optional_port(&host[i + 1..]) {
            return Err(format!("invalid port {:?} after host", &host[i + 1..]));
        }
        if let Some(zone) = host[..i].find("%25") {
            return Ok(esc(&host[..zone], Mode::Host)? + &esc(&host[zone..i], Mode::Zone)? + &esc(&host[i..], Mode::Host)?);
        }
    } else if let Some(i) = host.rfind(':') {
        if !valid_optional_port(&host[i..]) {
            return Err(format!("invalid port {:?} after host", &host[i..]));
        }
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
    let un = |s: &str| unescape(s, Mode::UserPassword).map_err(|e| e.to_string());
    let user = match info.split_once(':') {
        None => Userinfo { username: un(info)?, password: None },
        Some((u, p)) => Userinfo { username: un(u)?, password: Some(un(p)?) },
    };
    Ok((Some(user), host))
}

fn valid_encoded(s: &str, mode: Mode) -> bool {
    s.bytes().all(|b| b"!$&'()*+,;=:@[]%".contains(&b) || !should_escape(b, mode))
}

impl URL {
    fn set_path(&mut self, p: &str) -> Result<(), String> {
        self.Path = unescape(p, Mode::Path).map_err(|e| e.to_string())?;
        self.RawPath = if p == escape(&self.Path, Mode::Path) { String::new() } else { p.to_string() };
        Ok(())
    }

    fn set_fragment(&mut self, f: &str) -> Result<(), String> {
        self.Fragment = unescape(f, Mode::Fragment).map_err(|e| e.to_string())?;
        self.RawFragment = if f == escape(&self.Fragment, Mode::Fragment) { String::new() } else { f.to_string() };
        Ok(())
    }

    /// EscapedPath returns the escaped form of u.Path (the RawPath hint when it is a valid encoding of it).
    pub fn EscapedPath(&self) -> String {
        let hint_ok = !self.RawPath.is_empty()
            && valid_encoded(&self.RawPath, Mode::Path)
            && unescape(&self.RawPath, Mode::Path).is_ok_and(|p| p == self.Path);
        if hint_ok {
            self.RawPath.clone()
        } else if self.Path == "*" {
            "*".to_string()
        } else {
            escape(&self.Path, Mode::Path)
        }
    }

    /// EscapedFragment returns the escaped form of u.Fragment.
    pub fn EscapedFragment(&self) -> String {
        let hint_ok = !self.RawFragment.is_empty()
            && valid_encoded(&self.RawFragment, Mode::Fragment)
            && unescape(&self.RawFragment, Mode::Fragment).is_ok_and(|f| f == self.Fragment);
        if hint_ok { self.RawFragment.clone() } else { escape(&self.Fragment, Mode::Fragment) }
    }

    fn authority(&self) -> String {
        let has_auth = !self.Scheme.is_empty() || !self.Host.is_empty() || self.User.is_some();
        if !has_auth || (self.OmitHost && self.Host.is_empty() && self.User.is_none()) {
            return String::new();
        }
        let mut s = String::new();
        if !self.Host.is_empty() || !self.Path.is_empty() || self.User.is_some() {
            s.push_str("//");
        }
        if let Some(ui) = &self.User {
            s = format!("{s}{ui}@");
        }
        s + &escape(&self.Host, Mode::Host)
    }

    /// String reassembles the URL into a valid URL string.
    pub fn String(&self) -> String {
        let mut buf = if self.Scheme.is_empty() { String::new() } else { format!("{}:", self.Scheme) };
        if !self.Opaque.is_empty() {
            buf.push_str(&self.Opaque);
        } else {
            buf.push_str(&self.authority());
            let path = self.EscapedPath();
            if !path.is_empty() && !path.starts_with('/') && !self.Host.is_empty() {
                buf.push('/');
            }
            // RFC 3986 4.2: a relative path whose first segment has a colon needs "./".
            if buf.is_empty() && path.split('/').next().is_some_and(|s| s.contains(':')) {
                buf.push_str("./");
            }
            buf.push_str(&path);
        }
        if self.ForceQuery || !self.RawQuery.is_empty() {
            buf = format!("{buf}?{}", self.RawQuery);
        }
        if !self.Fragment.is_empty() {
            buf = format!("{buf}#{}", self.EscapedFragment());
        }
        buf
    }

    /// Redacted is like String but replaces any password with "xxxxx".
    pub fn Redacted(&self) -> String {
        let mut u = self.clone();
        if let Some(ui) = u.User.as_mut().filter(|ui| ui.password.is_some()) {
            ui.password = Some("xxxxx".to_string());
        }
        u.String()
    }

    pub fn IsAbs(&self) -> bool {
        !self.Scheme.is_empty()
    }

    /// Parse parses `reference` in the context of the receiver (`url::Url::join`; the receiver must be absolute).
    pub fn Parse(&self, reference: &str) -> Result<URL> {
        let base = ::url::Url::parse(&self.String())?;
        Parse(base.join(reference)?.as_str())
    }

    /// Query parses RawQuery (malformed pairs are skipped).
    pub fn Query(&self) -> Values {
        ParseQueryPartial(&self.RawQuery).0
    }

    /// RequestURI returns the encoded path?query (or opaque?query) used in an HTTP request line.
    pub fn RequestURI(&self) -> String {
        let mut result = self.Opaque.clone();
        if result.is_empty() {
            result = self.EscapedPath();
            if result.is_empty() {
                result = "/".to_string();
            }
        } else if result.starts_with("//") {
            result = format!("{}:{}", self.Scheme, result);
        }
        if self.ForceQuery || !self.RawQuery.is_empty() {
            result = format!("{result}?{}", self.RawQuery);
        }
        result
    }

    /// Hostname returns Host without a valid port (and without the IPv6 brackets).
    pub fn Hostname(&self) -> String {
        split_host_port(&self.Host).0
    }

    /// Port returns the port of Host, without the colon.
    pub fn Port(&self) -> String {
        split_host_port(&self.Host).1
    }
}

fn split_host_port(host_port: &str) -> (String, String) {
    let (mut host, mut port) = (host_port, "");
    if let Some(colon) = host_port.rfind(':').filter(|&c| valid_optional_port(&host_port[c..])) {
        (host, port) = (&host_port[..colon], &host_port[colon + 1..]);
    }
    let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    (host.to_string(), port.to_string())
}

impl fmt::Display for URL {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.String())
    }
}

impl std::str::FromStr for URL {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<URL> {
        Parse(s)
    }
}

/// Splits a trailing "?query" off `rest` (a lone trailing '?' is a forced empty query).
fn split_query<'a>(u: &mut URL, rest: &'a str) -> &'a str {
    if rest.ends_with('?') && rest.matches('?').count() == 1 {
        u.ForceQuery = true;
        return &rest[..rest.len() - 1];
    }
    match rest.split_once('?') {
        Some((p, q)) => {
            u.RawQuery = q.to_string();
            p
        }
        None => rest,
    }
}

fn check_relative(rest: &str, via_request: bool) -> Result<(), String> {
    if via_request {
        return Err("invalid URI for request".to_string());
    }
    // Avoid confusion with malformed schemes, like cache_object:foo/bar.
    if rest.split('/').next().is_some_and(|s| s.contains(':')) {
        return Err("first path segment in URL cannot contain colon".to_string());
    }
    Ok(())
}

/// Parses the "//authority" of `rest` into `u` and returns the path that follows it.
fn split_authority<'a>(u: &mut URL, rest: &'a str, via_request: bool) -> Result<&'a str, String> {
    let net_path = !u.Scheme.is_empty() || (!via_request && !rest.starts_with("///"));
    if net_path && rest.starts_with("//") {
        let r = &rest[2..];
        let (authority, path) = r.split_at(r.find('/').unwrap_or(r.len()));
        (u.User, u.Host) = parse_authority(authority)?;
        return Ok(path);
    }
    u.OmitHost = !u.Scheme.is_empty() && rest.starts_with('/');
    Ok(rest)
}

fn parse(raw: &str, via_request: bool) -> Result<URL, String> {
    if raw.bytes().any(|b| b < b' ' || b == 0x7f) {
        return Err("net/url: invalid control character in URL".to_string());
    }
    if raw.is_empty() && via_request {
        return Err("empty url".to_string());
    }
    let mut u = URL::default();
    if raw == "*" {
        u.Path = "*".to_string();
        return Ok(u);
    }
    let (scheme, rest) = get_scheme(raw)?;
    u.Scheme = scheme.to_lowercase();
    let rest = split_query(&mut u, rest);
    if !rest.starts_with('/') {
        if !u.Scheme.is_empty() {
            u.Opaque = rest.to_string(); // rootless paths are opaque (RFC 3986)
            return Ok(u);
        }
        check_relative(rest, via_request)?;
    }
    let rest = split_authority(&mut u, rest, via_request)?;
    u.set_path(rest)?;
    Ok(u)
}

/// Parse parses a raw URL (or reference); a `#fragment` is split off first.
pub fn Parse(raw: &str) -> Result<URL> {
    let (u, frag) = raw.split_once('#').unwrap_or((raw, ""));
    let err = |e: String| anyhow!("parse {:?}: {}", u, e);
    let mut url = parse(u, false).map_err(err)?;
    if !frag.is_empty() {
        url.set_fragment(frag).map_err(|e| anyhow!("parse {:?}: {}", raw, e))?;
    }
    Ok(url)
}

/// ParseRequestURI parses a raw URL assumed to come from an HTTP request line.
pub fn ParseRequestURI(raw: &str) -> Result<URL> {
    parse(raw, true).map_err(|e| anyhow!("parse {:?}: {}", raw, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let u = Parse("https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag").unwrap();
        assert_eq!((u.Scheme.as_str(), u.Host.as_str(), u.Path.as_str()), ("https", "example.com:9000", "/a b/c"));
        assert_eq!((u.Hostname(), u.Port()), ("example.com".to_string(), "9000".to_string()));
        assert_eq!(u.String(), "https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag");
        assert_eq!(u.Query().Get("y"), "2");
        assert_eq!(u.Redacted(), "https://user:xxxxx@example.com:9000/a%20b/c?x=1&y=2#frag");
    }

    #[test]
    fn host_port_is_kept_verbatim_and_relative_paths_parse() {
        assert_eq!(Parse("http://h:80/p").unwrap().Host, "h:80");
        assert_eq!(Parse("/mnt/disk1").unwrap().Path, "/mnt/disk1");
        assert_eq!(Parse("[::1]:9000").unwrap_err().to_string().contains("colon"), true);
        assert_eq!(Parse("http://[::1]:9000/x").unwrap().Hostname(), "::1");
        assert!(Parse("http://h/%zz").is_err());
    }

    #[test]
    fn raw_path_keeps_an_escaped_slash() {
        let u = ParseRequestURI("/b/o%2Fk?x").unwrap();
        assert_eq!((u.Path.as_str(), u.RawPath.as_str()), ("/b/o/k", "/b/o%2Fk"));
        assert_eq!(u.RequestURI(), "/b/o%2Fk?x");
    }

    #[test]
    fn parse_resolves_against_the_receiver() {
        let u = Parse("https://h/a/b").unwrap();
        assert_eq!(u.Parse("../c").unwrap().String(), "https://h/c");
    }
}
