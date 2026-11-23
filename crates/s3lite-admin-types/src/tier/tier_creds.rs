use crate::tier::b64bytes::b64bytes;
use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::service_principal_auth::ServicePrincipalAuth;

/// TierCreds is used to pass remote tier credentials in a tier-edit operation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierCreds {
    #[serde(rename = "access", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "secret", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,

    #[serde(rename = "awsrole")]
    pub aws_role: bool,
    #[serde(rename = "awsroleWebIdentity", skip_serializing_if = "String::is_empty")]
    pub aws_role_web_identity_token_file: String,
    #[serde(rename = "awsroleARN", skip_serializing_if = "String::is_empty")]
    pub aws_role_arn: String,

    #[serde(rename = "azSP")]
    pub az_sp: ServicePrincipalAuth,

    #[serde(rename = "creds", with = "b64bytes")]
    pub creds_json: Vec<u8>,
}
