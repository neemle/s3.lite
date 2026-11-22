use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::TagCtx;
use s3lite_service_core::cmd::get_condition_values_with_tags;
use s3lite_auth::auth;
use crate::internal::http as xhttp;
use s3lite_policy::domain::policy;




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
    async fn anonymous_allowed(&self, auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action) -> bool {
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
    async fn credentials_allowed(&self, auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action) -> bool {
        auth.iam.iam_sys.is_allowed(policy::Args {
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

pub async fn is_put_action_allowed_caller_with(auth: &AuthCtx<'_>, request_head: &ReqHead, action: policy::Action, caller: PutCaller<'_>) -> APIErrorCode {
    // Do not check for PutObjectRetentionAction permission,
    // if neither retention values nor a replica retention revision are set.
    // Can happen when bucket has default lock config set
    if action == policy::PUT_OBJECT_RETENTION_ACTION &&
        xhttp::hdr::get(&request_head.headers, xhttp::AMZ_OBJECT_LOCK_MODE).is_empty() &&
        xhttp::hdr::get(&request_head.headers, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE).is_empty() &&
        xhttp::hdr::get(&request_head.headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP).is_empty() {
        return ERR_NONE;
    }

    let allowed = if caller.cred.access_key.is_empty() {
        caller.anonymous_allowed(auth, request_head, action).await
    } else {
        caller.credentials_allowed(auth, request_head, action).await
    };
    if allowed { ERR_NONE } else { ERR_ACCESS_DENIED }
}
