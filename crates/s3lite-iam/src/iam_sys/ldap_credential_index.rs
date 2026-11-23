use crate::internal::auth;
use std::collections::HashMap;

// The LDAP users that hold active credentials, as collected for a group membership refresh.
#[derive(Default)]
pub(super) struct LdapCredentialIndex {
    // List of unique LDAP (parent) user DNs that have active creds
    pub(super) actual_dns: Vec<String>,
    // Map of LDAP user (internal representation) to list of active credential objects
    pub(super) credentials_by_parent: HashMap<String, Vec<auth::Credentials>>,
    // DN to ldap username mapping for each LDAP user
    pub(super) username_by_actual_dn: HashMap<String, String>,
    // External (actual) LDAP DN to internal normalized representation
    pub(super) parent_by_actual_dn: HashMap<String, String>,
}

impl LdapCredentialIndex {
    // Collects a newly encountered LDAP user.
    pub(super) fn register_user(&mut self, parent_user: &str, ldap_username: String, ldap_actual_dn: String) {
        self.actual_dns.push(ldap_actual_dn.clone());
        self.username_by_actual_dn.insert(ldap_actual_dn.clone(), ldap_username);
        self.parent_by_actual_dn.insert(ldap_actual_dn, parent_user.to_string());
    }
}
