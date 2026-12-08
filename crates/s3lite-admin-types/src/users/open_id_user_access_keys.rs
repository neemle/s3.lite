use s3lite_kernel::vendor_key;
use crate::de_vec_nil;
use crate::ser_vec_nil;
use serde::{Deserialize, Serialize};
use crate::users::ServiceAccountInfo;

// The access key of the OpenID user, under `{vendor}AccessKey`.
vendor_key!(access_key_key, Ident::name("AccessKey"));

/// OpenIDUserAccessKeys contains the access keys of an OpenID user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDUserAccessKeys {
    #[serde(flatten, with = "access_key_key")]
    pub srv_access_key: String,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "readableName")]
    pub readable_name: String,
    #[serde(rename = "serviceAccounts", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub service_accounts: Vec<ServiceAccountInfo>,
    #[serde(rename = "stsKeys", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub sts_keys: Vec<ServiceAccountInfo>,
}
