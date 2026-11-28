use crate::cmd::{
    AuthCtx, ReqHead, TagCtx, get_condition_values_with_tags,
};
use s3lite_policy::domain::policy;
use s3lite_auth::auth;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use std::ops::Deref;

/// The authenticated caller of a PUT-style authorization (what `PutTarget` plus the credentials resolve to).
pub struct PutCaller<'a> {
    pub bucket_name: &'a str,
    pub object_name: &'a str,
    pub request_tags: Option<&'a str>,
    pub cred: &'a auth::Credentials,
    pub owner: bool,
}

impl PutCaller<'_> {
// Is the action allowed by the bucket policy for an anonymous caller?
    pub(super) async fn anonymous_allowed(&self, auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action) -> bool {
        auth.buckets.policy_sys.is_allowed(policy::BucketPolicyArgs {
            account_name: self.cred.access_key.clone(),
            groups: self.cred.groups.clone(),
            action,
            bucket_name: self.bucket_name.to_string(),
            condition_values: get_condition_values_with_tags(auth.iam, request_head, "", &auth::anonymous_credentials(), TagCtx { existing: "", request: self.request_tags }),
            is_owner: false,
            object_name: self.object_name.to_string(),
            ..Default::default()
        }).await
    }

// Is the action allowed by the policies of the credential?
    pub(super) async fn credentials_allowed(&self, auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action, iam: &(impl Deref<Target: RequestAuthorizer> + Sync)) -> bool {
        iam.is_allowed(policy::Args {
            account_name: self.cred.access_key.clone(),
            groups: self.cred.groups.clone(),
            action,
            bucket_name: self.bucket_name.to_string(),
            condition_values: get_condition_values_with_tags(auth.iam, request_head, "", self.cred, TagCtx { existing: "", request: self.request_tags }),
            object_name: self.object_name.to_string(),
            is_owner: self.owner,
            claims: self.cred.claims.clone(),
            ..Default::default()
        }).await
    }
}
