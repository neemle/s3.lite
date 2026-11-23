use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

// ---------------------------------------------------------------------------------------------
// URL (Go: net/url.URL, the subset returned by Client.EndpointURL)

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct URL {
    pub scheme: String,
    pub host: String,
    pub path: String,
    pub raw_query: String,
}

impl URL {
pub fn hostname(&self) -> String {
        let host = self.host.as_str();
        if let Some(rest) = host.strip_prefix('[') {
            // a bracketed host is an IPv6 literal; without the closing bracket it is not a host:port pair
            return match rest.find(']') {
                Some(end) => rest[..end].to_string(),
                None => host.to_string(),
            };
        }
        match host.rfind(':') {
            Some(i) if !host[i + 1..].is_empty() && host[i + 1..].chars().all(|character| character.is_ascii_digit()) => host[..i].to_string(),
            _ => host.to_string(),
        }
    }

pub fn port(&self) -> String {
        let host = self.host.as_str();
        if host.starts_with('[') && !host.contains(']') {
            return String::new();
        }
        match host.rfind(':') {
            Some(i) if !host[i + 1..].is_empty() && host[i + 1..].chars().all(|character| character.is_ascii_digit()) => host[i + 1..].to_string(),
            _ => String::new(),
        }
    }
}

impl std::fmt::Display for URL {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl URL {
pub fn string(&self) -> String {
        let mut text = String::new();
        if self.scheme != "" {
            text.push_str(&self.scheme);
            text.push_str("://");
        }
        text.push_str(&self.host);
        text.push_str(&self.path);
        if self.raw_query != "" {
            text.push('?');
            text.push_str(&self.raw_query);
        }
        text
    }

/// Converts to the vendored net/url URL (Go: the same *url.URL type).
    pub fn to_net_url(&self) -> s3lite_urlkit::URL {
        s3lite_urlkit::URL {
            scheme: self.scheme.clone(),
            host: self.host.clone(),
            path: self.path.clone(),
            raw_query: self.raw_query.clone(),
            ..Default::default()
        }
    }
}
