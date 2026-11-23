use serde::{Deserialize, Serialize};
use crate::users::OpenIDUserAccessKeys;

/// ListAccessKeysOpenIDResp is the response body of the list access keys call for OpenID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAccessKeysOpenIDResp {
    #[serde(rename = "configName")]
    pub config_name: String,
    #[serde(rename = "users")]
    pub users: Vec<OpenIDUserAccessKeys>,
}
