use crate::escape::{Mode, escape, unescape};
use crate::values::{Values, parse_query_partial};
use anyhow::Result;
use std::fmt;
use crate::url::Userinfo;
use crate::url::valid_parse::{parse_text, split_host_port, valid_encoded};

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
    pub fragment: String,       // decoded fragment, without '#'
}

impl URL {
pub(super) fn set_path(&mut self, path: &str) -> Result<(), String> {
        self.path = unescape(path, Mode::Path).map_err(|error| error.to_string())?;
        self.raw_path = if path == escape(&self.path, Mode::Path) { String::new() } else { path.to_string() };
        Ok(())
    }

pub(super) fn set_fragment(&mut self, fragment: &str) -> Result<(), String> {
        self.fragment = unescape(fragment, Mode::Fragment).map_err(|error| error.to_string())?;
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

pub(super) fn authority(&self) -> String {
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
            buffer = format!("{buffer}#{}", escape(&self.fragment, Mode::Fragment));
        }
        buffer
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

impl fmt::Display for URL {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string())
    }
}

#[cfg(test)]
#[path = "url_tests.rs"]
mod url_tests;
