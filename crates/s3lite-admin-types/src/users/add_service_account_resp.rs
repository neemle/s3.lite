use serde::{Deserialize, Serialize};
use crate::users::Credentials;

/// AddServiceAccountResp is the response body of the add service account admin call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddServiceAccountResp {
    #[serde(rename = "credentials")]
    pub credentials: Credentials,
}
