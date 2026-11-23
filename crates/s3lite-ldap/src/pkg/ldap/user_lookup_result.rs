use std::collections::HashMap;

/// UserLookupResult returns the DN found for the test user and their group memberships.
#[derive(Clone, Debug, Default)]
pub struct UserLookupResult {
    pub dn: String,
    pub dn_attributes: HashMap<String, Vec<String>>,
    pub group_dn_memberships: Vec<String>,
}
