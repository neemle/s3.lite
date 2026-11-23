use serde::{Deserialize, Serialize};

/// LDAPSpecificAccessKeyInfo contains LDAP-specific information about an access key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LDAPSpecificAccessKeyInfo {
    #[serde(rename = "username")]
    pub username: String,
}
