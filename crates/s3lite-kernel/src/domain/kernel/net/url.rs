use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port_host::{escape_bytes, escape_fragment, escape_host, parse_host, should_escape_path, split_host_port_loose, valid_encoded};
use crate::domain::kernel::net::parse_url::{parse_query, parse_url};
use crate::domain::kernel::net::userinfo::Userinfo;

/// URL - a parsed URL with the field layout of Go's net/url.URL.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct URL {
    pub scheme: String,
    pub opaque: String,         // encoded opaque data
    pub user: Option<Userinfo>, // username and password information
    pub host: String,           // host or host:port
    pub path: String,           // path (relative paths may omit leading slash)
    pub raw_path: String,        // encoded path hint (see EscapedPath method)
    pub omit_host: bool,         // do not emit empty host (authority)
    pub force_query: bool,       // append a query ('?') even if RawQuery is empty
    pub raw_query: String,       // encoded query values, without '?'
    pub fragment: String,       // fragment for references, without '#'
    pub raw_fragment: String,    // encoded fragment hint (see EscapedFragment method)
}

impl URL {
/// IsEmpty - returns true if URL is empty or not.
    pub fn is_blank(&self) -> bool {
        self.string() == ""
    }

/// Hostname returns u.Host, stripping any valid port number if present.
    pub fn hostname(&self) -> String {
        split_host_port_loose(&self.host).0
    }

/// Port returns the port part of u.Host, without the leading colon.
    pub fn port(&self) -> String {
        split_host_port_loose(&self.host).1
    }

/// IsAbs reports whether the URL is absolute.
    pub fn is_abs(&self) -> bool {
        !self.scheme.is_empty()
    }

/// rawPathIsCanonical - RawPath is a valid encoding of Path, so it can be used as is.
    fn raw_path_is_canonical(&self) -> bool {
        !self.raw_path.is_empty()
            && valid_encoded(&self.raw_path)
            && super::super::url::path_unescape(&self.raw_path)
                .map(|path| path == self.path)
                .unwrap_or(false)
    }

/// EscapedPath returns the escaped form of u.Path.
    pub fn escaped_path(&self) -> String {
        if self.raw_path_is_canonical() {
            return self.raw_path.clone();
        }
        if self.path == "*" {
            return "*".to_string(); // don't escape (Issue 11202)
        }
        escape_bytes(&self.path, should_escape_path)
    }

/// Query parses RawQuery and returns the corresponding values.
    pub fn query(&self) -> HashMap<String, Vec<String>> {
        parse_query(&self.raw_query)
    }

/// RequestURI returns the encoded path?query or opaque?query string.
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
            result.push('?');
            result.push_str(&self.raw_query);
        }
        result
    }

/// goString - Go's url.URL.String().
    pub(super) fn go_string(&self) -> String {
        let mut buffer = String::new();
        if !self.scheme.is_empty() {
            buffer.push_str(&self.scheme);
            buffer.push(':');
        }
        if !self.opaque.is_empty() {
            buffer.push_str(&self.opaque);
        } else {
            self.push_hier_part(&mut buffer);
        }
        if self.force_query || !self.raw_query.is_empty() {
            buffer.push('?');
            buffer.push_str(&self.raw_query);
        }
        if !self.fragment.is_empty() {
            buffer.push('#');
            buffer.push_str(&self.escape_fragment());
        }
        buffer
    }

/// pushHierPart - appends `[//authority]path` of a non-opaque URL.
    fn push_hier_part(&self, buffer: &mut String) {
        self.push_authority(buffer);
        let path = self.escaped_path();
        if !path.is_empty() && !path.starts_with('/') && !self.host.is_empty() {
            buffer.push('/');
        }
        if buffer.is_empty() {
            // RFC 3986 §4.2: a relative-path reference's first segment can't contain a colon.
            let seg = path.split('/').next().unwrap_or("");
            if seg.contains(':') {
                buffer.push_str("./");
            }
        }
        buffer.push_str(&path);
    }

/// pushAuthority - appends `//user@host` when the URL has an authority part.
    fn push_authority(&self, buffer: &mut String) {
        if self.scheme.is_empty() && self.host.is_empty() && self.user.is_none() {
            return;
        }
        if self.omit_host && self.host.is_empty() && self.user.is_none() {
            // omit empty host
            return;
        }
        if !self.host.is_empty() || !self.path.is_empty() || self.user.is_some() {
            buffer.push_str("//");
        }
        if let Some(user) = &self.user {
            buffer.push_str(&user.string());
            buffer.push('@');
        }
        if !self.host.is_empty() {
            buffer.push_str(&escape_host(&self.host));
        }
    }

/// escapedFragment - RawFragment when it is a valid encoding of Fragment, else Fragment escaped.
    pub(super) fn escape_fragment(&self) -> String {
        let raw_is_canonical = !self.raw_fragment.is_empty()
            && super::super::url::path_unescape(&self.raw_fragment)
                .map(|f| f == self.fragment)
                .unwrap_or(false);
        if raw_is_canonical {
            self.raw_fragment.clone()
        } else {
            escape_fragment(&self.fragment)
        }
    }

/// String - returns string representation of URL. Default ports (80 for http,
    /// 443 for https) are removed.
    pub fn string(&self) -> String {
        let mut url = self.clone();
        if let Some(host) = self.host_without_default_port() {
            url.host = host;
        }
        url.go_string()
    }

/// hostWithoutDefaultPort - the host with the default port (80 for http, 443 for https) removed;
    /// None when there is nothing to remove.
    fn host_without_default_port(&self) -> Option<String> {
        if self.host.is_empty() {
            return None;
        }
        let host = parse_host(&self.host).ok()?;
        let is_default_port = (self.scheme == "http" && host.is_port_set && host.port.0 == 80)
            || (self.scheme == "https" && host.is_port_set && host.port.0 == 443);
        if !is_default_port {
            return None;
        }
        // Like pkg, the bare name is used (an IPv6 literal loses its brackets).
        Some(host.name)
    }
}

impl fmt::Display for URL {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl serde::Serialize for URL {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> serde::Deserialize<'de> for URL {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(URL::default());
        }
        parse_url(&text).map_err(serde::de::Error::custom)
    }
}

impl std::str::FromStr for URL {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        parse_url(text)
    }
}
