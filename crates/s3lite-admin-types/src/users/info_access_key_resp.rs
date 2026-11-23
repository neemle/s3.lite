use serde::{Deserialize, Serialize};
use crate::users::InfoServiceAccountResp;
use crate::users::OpenIDSpecificAccessKeyInfo;
use crate::users::LDAPSpecificAccessKeyInfo;

/// InfoAccessKeyResp is the response body of the info access key call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoAccessKeyResp {
    #[serde(rename = "AccessKey")]
    pub access_key: String,

    #[serde(flatten)]
    pub info_service_account_resp: InfoServiceAccountResp,

    #[serde(rename = "userType")]
    pub user_type: String,
    #[serde(rename = "userProvider")]
    pub user_provider: String,

    #[serde(rename = "ldapSpecificInfo")]
    pub ldap_specific_info: LDAPSpecificAccessKeyInfo,
    #[serde(rename = "openIDSpecificInfo")]
    pub open_id_specific_info: OpenIDSpecificAccessKeyInfo,
}
