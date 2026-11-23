use s3lite_time::Timestamp;
use s3lite_policy::domain::policy;

/// What the update of a service account may change.
#[derive(Debug, Clone, Default)]
pub struct UpdateServiceAccountOpts {
    pub session_policy: Option<policy::Policy>,
    pub secret_key: String,
    pub status: String,
    pub name: String,
    pub description: String,
    pub expiration: Option<Timestamp>,
    // parentUser, when set, is the parent the caller was authorized for; an
    // account stored under another parent is refused as absent.
    pub parent_user: String,
}
