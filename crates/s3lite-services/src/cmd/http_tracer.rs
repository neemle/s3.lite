//! PORT OF go-src/cmd/http-tracer.go (200 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use crate::vendor::net_http as http;
use crate::admin_types;
use crate::internal::handlers;
use crate::internal::http as xhttp;
use crate::internal::mcontext;

pub static ldapPwdRegex: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("(?s)(^.*?)LDAPPassword=([^&]*?)(&(.*?))?$").unwrap());

// redact LDAP password if part of string
pub fn redactLDAPPwd(s: &str) -> String {
    if let Some(caps) = ldapPwdRegex.captures(s) {
        // Go's FindStringSubmatch returns "" for unmatched optional groups; len(parts) > 3 always holds on match.
        let parts: Vec<&str> = (0..caps.len()).map(|i| caps.get(i).map_or("", |m| m.as_str())).collect();
        if parts.len() > 3 {
            return parts[1].to_string() + "LDAPPassword=*REDACTED*" + parts[3];
        }
    }
    s.to_string()
}






