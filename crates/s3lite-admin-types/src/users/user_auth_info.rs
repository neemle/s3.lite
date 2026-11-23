use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// UserInfo / AddOrUpdateUserReq
// ---------------------------------------------------------------------------------------------

/// UserAuthType - user authentication type.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserAuthInfo {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "authServer", skip_serializing_if = "String::is_empty")]
    pub auth_server: String,
    #[serde(rename = "authServerUserID", skip_serializing_if = "String::is_empty")]
    pub auth_server_user_id: String,
}
