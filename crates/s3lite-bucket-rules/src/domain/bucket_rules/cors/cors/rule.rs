use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::validate_wildcard::match_single_wildcard;

/// Rule is a single <CORSRule>.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(rename = "AllowedHeader", default)]
    pub allowed_headers: Vec<String>,
    #[serde(rename = "AllowedMethod", default)]
    pub allowed_methods: Vec<String>,
    #[serde(rename = "AllowedOrigin", default)]
    pub allowed_origins: Vec<String>,
    #[serde(rename = "ExposeHeader", default)]
    pub expose_headers: Vec<String>,
    #[serde(rename = "MaxAgeSeconds", default)]
    pub max_age_seconds: i64,

    #[serde(skip)]
    pub max_age_seconds_set: bool,
}

impl Rule {
pub(crate) fn match_allowed_origin(&self, origin: &str) -> (String, bool) {
        for allowed_origin in &self.allowed_origins {
            if match_single_wildcard(allowed_origin, origin) {
                return (allowed_origin.clone(), true);
            }
        }
        (String::new(), false)
    }

/// HasAllowedMethod reports whether the rule allows the given HTTP method.
    pub(crate) fn has_allowed_method(&self, method: &str) -> bool {
        for candidate in &self.allowed_methods {
            if candidate == method {
                return true;
            }
        }
        false
    }

/// FilterAllowedHeaders returns the subset of reqHeaders permitted by the rule
    /// and whether every requested header was allowed.
    pub fn filter_allowed_headers(&self, req_headers: &[String]) -> (Option<Vec<String>>, bool) {
        let mut allowed: Option<Vec<String>> = None;
        for header in req_headers {
            let header = header.trim();
            if header == "" {
                continue;
            }
            if !self.header_allowed(header) {
                return (None, false);
            }
            allowed.get_or_insert_with(Vec::new).push(header.to_string());
        }
        (allowed, true)
    }

pub(crate) fn header_allowed(&self, header: &str) -> bool {
        for candidate in &self.allowed_headers {
            if match_single_wildcard(&candidate.to_lowercase(), &header.to_lowercase()) {
                return true;
            }
        }
        false
    }
}
