//! Who is this access key, and may the request do what it asks.
#![warn(unused_must_use)]
use anyhow::Result;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::iam::UserIdentity;

/// The decision of the request path.
#[async_trait::async_trait]
pub trait RequestAuthorizer: Send + Sync {
    /// Is the request described by `args` allowed (identity policies, groups, session and bucket policies of the account).
    async fn is_allowed(&self, args: policy::Args) -> bool;
    /// Does the named canned policy allow `args`.
    async fn does_policy_allow(&self, policy: &str, args: policy::Args) -> bool;
    /// The policy sets of the account whose explicit deny must win on a request.
    async fn policy_sets_for_explicit_deny(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>>;
    /// The policy sets that decide whether a caller without read access to the tags may still read them.
    async fn unread_tag_policy_sets(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>>;
}

/// The secret key a service account is stored with (site replication reads its replicator account through it).
#[async_trait::async_trait]
pub trait IamSecretKeys: Send + Sync {
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: s3lite_types::reloc::iam::IAMUserType) -> Result<String>;
}

/// Looking an access key up (signature checks, session tokens).
#[async_trait::async_trait]
pub trait CredentialLookup: Send + Sync {
    /// The identity of an access key (users, service accounts and STS accounts), with whether it was found.
    async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)>;
    /// The identity of a regular or service account key and whether it exists.
    async fn get_user(&self, ctx: &Ctx, access_key: &str) -> (UserIdentity, bool);
    /// The stored identity record of the cache.
    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)>;
    /// Is the key a temporary (STS) account, and the name of its parent.
    fn is_temp_user(&self, name: &str) -> Result<(bool, String)>;
    /// Is the key a service account, and the name of its parent.
    fn is_service_account(&self, name: &str) -> Result<(bool, String)>;
}
