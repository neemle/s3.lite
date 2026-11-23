use serde::{Deserialize, Serialize};
use crate::users::AddOrUpdateUserReq;

/// SRIAMUser - represents a regular (IAM) user to be replicated. A nil UserReq
/// implies that a user delete operation should be replicated on the peer cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRIAMUser {
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "isDeleteReq")]
    pub is_delete_req: bool,
    #[serde(rename = "userReq")]
    pub user_req: Option<AddOrUpdateUserReq>,
}
