use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::constants::{MAX_CORS_MAX_AGE_SECONDS, MAX_CORS_RULE_ID_LEN};
use crate::domain::bucket_rules::cors::cors::xml_cors::supported_methods;
use crate::domain::bucket_rules::cors::cors::rule::Rule;

/// validate_cors_rule - checks one rule against the S3 constraints.
pub(super) fn validate_cors_rule(rule: &Rule) -> Result<()> {
    // utf8.ValidString(r.ID): always true for Rust strings
    if rule.id.chars().count() > MAX_CORS_RULE_ID_LEN {
        return Err(anyhow!("CORSRule ID exceeds the maximum length of 255 characters"));
    }
    if rule.allowed_origins.len() == 0 {
        return Err(anyhow!("CORSRule must contain at least one AllowedOrigin"));
    }
    if rule.allowed_methods.len() == 0 {
        return Err(anyhow!("CORSRule must contain at least one AllowedMethod"));
    }
    for origin in &rule.allowed_origins {
        validate_wildcard_value("AllowedOrigin", origin)?;
    }
    if let Some(method) = rule.allowed_methods.iter().find(|method| !supported_methods(method)) {
        return Err(anyhow!("unsupported method in CORSRule: {}", method));
    }
    for header in &rule.allowed_headers {
        validate_wildcard_value("AllowedHeader", header)?;
    }
    if rule.expose_headers.iter().any(|header| header == "") {
        return Err(anyhow!("ExposeHeader must not be empty"));
    }
    if rule.max_age_seconds < 0 {
        return Err(anyhow!("MaxAgeSeconds must not be negative"));
    }
    if rule.max_age_seconds > MAX_CORS_MAX_AGE_SECONDS {
        return Err(anyhow!("MaxAgeSeconds exceeds the maximum S3 integer value"));
    }
    Ok(())
}

/// validate_wildcard_value - an AllowedOrigin / AllowedHeader value: non-empty, no '?', at most one '*'.
fn validate_wildcard_value(what: &str, value: &str) -> Result<()> {
    if value == "" {
        return Err(anyhow!("{} must not be empty", what));
    }
    if value.contains('?') {
        return Err(anyhow!("{} may not contain wildcard '?': {}", what, value));
    }
    if value.matches('*').count() > 1 {
        return Err(anyhow!("{} may contain at most one wildcard '*': {}", what, value));
    }
    Ok(())
}

pub fn match_single_wildcard(pattern: &str, value: &str) -> bool {
    let (prefix, suffix, found) = match pattern.split_once('*') {
        Some((prefix_part, suffix_part)) => (prefix_part, suffix_part, true),
        None => (pattern, "", false),
    };
    if !found {
        return pattern == value;
    }
    value.len() >= prefix.len() + suffix.len() && value.starts_with(prefix) && value.ends_with(suffix)
}
