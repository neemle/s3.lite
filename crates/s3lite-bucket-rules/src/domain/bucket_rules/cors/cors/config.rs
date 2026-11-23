use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::constants::MAX_CORS_RULES;
use crate::domain::bucket_rules::cors::cors::validate_wildcard::validate_cors_rule;
use crate::domain::bucket_rules::cors::cors::xml_name::XmlName;
use crate::domain::bucket_rules::cors::cors::rule::Rule;

/// Config is the S3 <CORSConfiguration> document.
// TODO(port): serialize with quick_xml::se::to_string_with_root("CORSConfiguration", &cfg)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(skip)]
    pub xml_name: XmlName, // `xml:"CORSConfiguration"`
    #[serde(rename = "CORSRule", default)]
    pub cors_rules: Vec<Rule>,
}

impl Config {
/// Validate checks the config against the S3 constraints.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.cors_rules.len() == 0 {
            return Err(anyhow!("CORSConfiguration must contain at least one rule"));
        }
        if self.cors_rules.len() > MAX_CORS_RULES {
            return Err(anyhow!("CORSConfiguration exceeds the maximum number of rules"));
        }
        for rule in &self.cors_rules {
            validate_cors_rule(rule)?;
        }
        Ok(())
    }
}

impl Config {
/// MatchRule returns the first rule whose origin and method both match, along
    /// with the configured origin pattern that matched.
    pub fn match_rule(&self, origin: &str, method: &str) -> (Option<&Rule>, String, bool) {
        for i in 0..self.cors_rules.len() {
            let rule = &self.cors_rules[i];
            let (matched_origin, origin_ok) = rule.match_allowed_origin(origin);
            if origin_ok && rule.has_allowed_method(method) {
                return (Some(rule), matched_origin, true);
            }
        }
        (None, String::new(), false)
    }

/// MatchPreflight returns the first rule whose origin and method match and
    /// whose AllowedHeaders permit every header in reqHeaders. Unlike MatchRule,
    /// this keeps evaluating subsequent rules until one fully satisfies the
    /// preflight request, since an earlier origin/method match with a more
    /// restrictive header list must not shadow a later, more permissive rule.
    pub fn match_preflight(
        &self,
        origin: &str,
        method: &str,
        req_headers: &[String],
    ) -> (Option<&Rule>, String, Option<Vec<String>>, Option<i64>, bool) {
        let mut max_age_seconds: Option<i64> = None;
        for i in 0..self.cors_rules.len() {
            let rule = &self.cors_rules[i];
            let (matched_origin, origin_ok) = rule.match_allowed_origin(origin);
            if !origin_ok || !rule.has_allowed_method(method) {
                continue;
            }
            let (allowed, headers_ok) = rule.filter_allowed_headers(req_headers);
            if !headers_ok {
                continue;
            }
            if rule.max_age_seconds_set || rule.max_age_seconds != 0 {
                max_age_seconds = Some(rule.max_age_seconds);
            }
            return (Some(rule), matched_origin, allowed, max_age_seconds, true);
        }
        (None, String::new(), None, None, false)
    }
}
