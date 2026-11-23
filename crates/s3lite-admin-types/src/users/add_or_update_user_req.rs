use crate::AccountStatus;
use serde::{Deserialize, Serialize};

/// AddOrUpdateUserReq allows to update user details such as secret key and
/// account status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddOrUpdateUserReq {
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "policy", skip_serializing_if = "String::is_empty")]
    pub policy: String,
    #[serde(rename = "status")]
    pub status: AccountStatus,
}
