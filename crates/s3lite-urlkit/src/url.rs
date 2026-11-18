//! `url.URL`: a URI reference with the fields Go code reads (decoded `Path` plus the `RawPath` hint, `Host` kept as
//! written including the port). It is not `url::Url`: HTTP request targets (`/bucket/key?x`), local drive paths and the
//! S3 object path decoding need relative references and a verbatim `host:port`, which `url::Url` normalises away.
//! Resolving a reference against a base (redirects) is `url::Url::join`.
#![warn(unused_must_use)]
use crate::escape::{escape, should_escape, unescape, Mode};
use crate::values::{parse_query_partial, Values};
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
            Some(password) => write!(f, ":{}", escape(password, Mode::UserPassword)),
            None => Ok(()),
        }
    }
}

/// A URL represents a parsed URL (technically, a URI reference).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct URL {
    pub scheme: String,
    pub opaque: String,         // encoded opaque data
    pub user: Option<Userinfo>, // username and password information
    pub host: String,           // host or host:port
    pub path: String,           // decoded path (relative paths may omit the leading slash)
    pub raw_path: String,        // encoded path hint (see EscapedPath)
    pub omit_host: bool,         // do not emit an empty host (authority)
    pub force_query: bool,       // append a '?' even if RawQuery is empty
    pub raw_query: String,       // encoded query values, without '?'
    pub fragment: String,       // fragment, without '#'
    pub raw_fragment: String,    // encoded fragment hint (see EscapedFragment)
}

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
            return Ok(esc(&host[..zone], Mode::Host)? + &esc(&host[zone..i], Mode::Zone)? + &esc(&host[i..], Mode::Host)?);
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

fn valid_encoded(text: &str, mode: Mode) -> bool {
    text.bytes().all(|byte| b"!$&'()*+,;=:@[]%".contains(&byte) || !should_escape(byte, mode))
}

impl URL {
    fn set_path(&mut self, path: &str) -> Result<(), String> {
        self.path = unescape(path, Mode::Path).map_err(|error| error.to_string())?;
        self.raw_path = if path == escape(&self.path, Mode::Path) { String::new() } else { path.to_string() };
        Ok(())
    }

    fn set_fragment(&mut self, f: &str) -> Result<(), String> {
        self.fragment = unescape(f, Mode::Fragment).map_err(|error| error.to_string())?;
        self.raw_fragment = if f == escape(&self.fragment, Mode::Fragment) { String::new() } else { f.to_string() };
        Ok(())
    }

    /// EscapedPath returns the escaped form of u.Path (the RawPath hint when it is a valid encoding of it).
    pub fn escaped_path(&self) -> String {
        let hint_ok = !self.raw_path.is_empty()
            && valid_encoded(&self.raw_path, Mode::Path)
            && unescape(&self.raw_path, Mode::Path).is_ok_and(|decoded| decoded == self.path);
        if hint_ok {
            self.raw_path.clone()
        } else if self.path == "*" {
            "*".to_string()
        } else {
            escape(&self.path, Mode::Path)
        }
    }

    /// EscapedFragment returns the escaped form of u.Fragment.
    pub fn escaped_fragment(&self) -> String {
        let hint_ok = !self.raw_fragment.is_empty()
            && valid_encoded(&self.raw_fragment, Mode::Fragment)
            && unescape(&self.raw_fragment, Mode::Fragment).is_ok_and(|f| f == self.fragment);
        if hint_ok { self.raw_fragment.clone() } else { escape(&self.fragment, Mode::Fragment) }
    }

    fn authority(&self) -> String {
        let has_auth = !self.scheme.is_empty() || !self.host.is_empty() || self.user.is_some();
        if !has_auth || (self.omit_host && self.host.is_empty() && self.user.is_none()) {
            return String::new();
        }
        let mut buffer = String::new();
        if !self.host.is_empty() || !self.path.is_empty() || self.user.is_some() {
            buffer.push_str("//");
        }
        if let Some(ui) = &self.user {
            buffer = format!("{buffer}{ui}@");
        }
        buffer + &escape(&self.host, Mode::Host)
    }

    /// String reassembles the URL into a valid URL string.
    pub fn string(&self) -> String {
        let mut buffer = if self.scheme.is_empty() { String::new() } else { format!("{}:", self.scheme) };
        if !self.opaque.is_empty() {
            buffer.push_str(&self.opaque);
        } else {
            buffer.push_str(&self.authority());
            let path = self.escaped_path();
            if !path.is_empty() && !path.starts_with('/') && !self.host.is_empty() {
                buffer.push('/');
            }
            // RFC 3986 4.2: a relative path whose first segment has a colon needs "./".
            if buffer.is_empty() && path.split('/').next().is_some_and(|segment| segment.contains(':')) {
                buffer.push_str("./");
            }
            buffer.push_str(&path);
        }
        if self.force_query || !self.raw_query.is_empty() {
            buffer = format!("{buffer}?{}", self.raw_query);
        }
        if !self.fragment.is_empty() {
            buffer = format!("{buffer}#{}", self.escaped_fragment());
        }
        buffer
    }

    pub fn is_abs(&self) -> bool {
        !self.scheme.is_empty()
    }

    /// Parse parses `reference` in the context of the receiver (`url::Url::join`; the receiver must be absolute).
    pub fn parse_text(&self, reference: &str) -> Result<URL> {
        let base = ::url::Url::parse(&self.string())?;
        parse_text(base.join(reference)?.as_str())
    }

    /// Query parses RawQuery (malformed pairs are skipped).
    pub fn query(&self) -> Values {
        parse_query_partial(&self.raw_query).0
    }

    /// RequestURI returns the encoded path?query (or opaque?query) used in an HTTP request line.
    pub fn request_uri(&self) -> String {
        let mut result = self.opaque.clone();
        if result.is_empty() {
            result = self.escaped_path();
            if result.is_empty() {
                result = "/".to_string();
            }
        } else if result.starts_with("//") {
            result = format!("{}:{}", self.scheme, result);
        }
        if self.force_query || !self.raw_query.is_empty() {
            result = format!("{result}?{}", self.raw_query);
        }
        result
    }

    /// Hostname returns Host without a valid port (and without the IPv6 brackets).
    pub fn hostname(&self) -> String {
        split_host_port(&self.host).0
    }

    /// Port returns the port of Host, without the colon.
    pub fn port(&self) -> String {
        split_host_port(&self.host).1
    }
}

fn split_host_port(host_port: &str) -> (String, String) {
    let (mut host, mut port) = (host_port, "");
    if let Some(colon) = host_port.rfind(':').filter(|&index| valid_optional_port(&host_port[index..])) {
        (host, port) = (&host_port[..colon], &host_port[colon + 1..]);
    }
    let host = host.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).unwrap_or(host);
    (host.to_string(), port.to_string())
}

impl fmt::Display for URL {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string())
    }
}

impl std::str::FromStr for URL {
    type Err = anyhow::Error;
    fn from_str(text: &str) -> Result<URL> {
        parse_text(text)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let url = parse_text("https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag").unwrap();
        assert_eq!((url.scheme.as_str(), url.host.as_str(), url.path.as_str()), ("https", "example.com:9000", "/a b/c"));
        assert_eq!((url.hostname(), url.port()), ("example.com".to_string(), "9000".to_string()));
        assert_eq!(url.string(), "https://user:pw@example.com:9000/a%20b/c?x=1&y=2#frag");
        assert_eq!(url.query().get_value("y"), "2");
    }

    #[test]
    fn host_port_is_kept_verbatim_and_relative_paths_parse() {
        assert_eq!(parse_text("http://h:80/p").unwrap().host, "h:80");
        assert_eq!(parse_text("/mnt/disk1").unwrap().path, "/mnt/disk1");
        assert_eq!(parse_text("[::1]:9000").unwrap_err().to_string().contains("colon"), true);
        assert_eq!(parse_text("http://[::1]:9000/x").unwrap().hostname(), "::1");
        assert!(parse_text("http://h/%zz").is_err());
    }

    #[test]
    fn raw_path_keeps_an_escaped_slash() {
        let url = parse_request_uri("/b/o%2Fk?x").unwrap();
        assert_eq!((url.path.as_str(), url.raw_path.as_str()), ("/b/o/k", "/b/o%2Fk"));
        assert_eq!(url.request_uri(), "/b/o%2Fk?x");
    }

    #[test]
    fn parse_resolves_against_the_receiver() {
        let url = parse_text("https://h/a/b").unwrap();
        assert_eq!(url.parse_text("../c").unwrap().string(), "https://h/c");
    }
}
