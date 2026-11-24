//! PORT OF go-src/cmd/http-tracer.go (200 lines)
#![warn(unused_must_use)]
use std::sync::LazyLock;

pub static LDAP_PWD_REGEX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("(?s)(^.*?)LDAPPassword=([^&]*?)(&(.*?))?$").unwrap());

// redact LDAP password if part of string
pub fn redact_ldap_pwd(text: &str) -> String {
    if let Some(caps) = LDAP_PWD_REGEX.captures(text) {
        // Go's FindStringSubmatch returns "" for unmatched optional groups; len(parts) > 3 always holds on match.
        let part = |index: usize| caps.get(index).map_or("", |matched| matched.as_str());
        return part(1).to_string() + "LDAPPassword=*REDACTED*" + part(3);
    }
    text.to_string()
}






