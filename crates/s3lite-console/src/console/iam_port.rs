//! IAM port of the console: identities, users, groups, policies and service accounts as the console
//! REST adapter sees them. The adapter (`console::*_api`) depends on this trait only; the implementation
//! over the server's IAM system lives in the root (`adapters::console_iam`) and is wired by the composition root.
use super::backend::BackendResult;
use async_trait::async_trait;
use std::collections::BTreeMap;

/// Identity is the logged-in principal of a console session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub access_key: String,
    /// owner is true for the root credentials (policies do not apply to the owner).
    pub owner: bool,
    /// secret_key signs the requests the console makes to the server on behalf of the session (never serialized).
    pub secret_key: String,
}

/// Access is one authorization question: may the identity perform `action` on bucket/object.
#[derive(Debug, Clone, Copy)]
pub struct Access<'a> {
    pub action: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    /// deny_only asks whether the action is not explicitly denied (operations on one's own resources).
    pub deny_only: bool,
}

impl<'a> Access<'a> {
    /// admin is an admin/kms action (no resource).
    pub fn admin(action: &'a str) -> Access<'a> {
        Access { action, bucket: "", object: "", deny_only: false }
    }

    /// own is an admin action on the caller's own resources: only an explicit deny blocks it.
    pub fn own(action: &'a str) -> Access<'a> {
        Access { action, bucket: "", object: "", deny_only: true }
    }

    /// s3 is an S3 action on a bucket (and object, may be empty).
    pub fn s3(action: &'a str, bucket: &'a str, object: &'a str) -> Access<'a> {
        Access { action, bucket, object, deny_only: false }
    }
}

/// UserEntry is a built-in IAM user.
#[derive(Debug, Clone, Default)]
pub struct UserEntry {
    pub access_key: String,
    /// "enabled" or "disabled".
    pub status: String,
    pub policies: Vec<String>,
    pub groups: Vec<String>,
}

/// NewUser is the add-user request.
#[derive(Debug, Clone, Default)]
pub struct NewUser {
    pub access_key: String,
    pub secret_key: String,
    pub groups: Vec<String>,
    pub policies: Vec<String>,
}

/// GroupEntry is an IAM group.
#[derive(Debug, Clone, Default)]
pub struct GroupEntry {
    pub name: String,
    /// "enabled" or "disabled".
    pub status: String,
    pub members: Vec<String>,
    pub policies: Vec<String>,
}

/// PolicyEntry is a canned policy with its JSON document.
#[derive(Debug, Clone, Default)]
pub struct PolicyEntry {
    pub name: String,
    pub document: String,
}

/// SvcAccountEntry is a service account (access key).
#[derive(Debug, Clone, Default)]
pub struct SvcAccountEntry {
    pub access_key: String,
    pub parent: String,
    pub name: String,
    pub description: String,
    /// RFC 3339; the Unix epoch means "no expiry".
    pub expiration: String,
    /// "on" or "off".
    pub status: String,
    /// Effective policy JSON (the embedded one, or the parent's when implied).
    pub policy: String,
    pub implied_policy: bool,
}

/// NewSvcAccount is the create-service-account request (empty keys are generated).
#[derive(Debug, Clone, Default)]
pub struct NewSvcAccount {
    pub parent: String,
    pub access_key: String,
    pub secret_key: String,
    pub name: String,
    pub description: String,
    /// RFC 3339 or empty.
    pub expiry: String,
    /// Session policy JSON or empty (inherit the parent's).
    pub policy: String,
}

/// SvcAccountUpdate carries the changes of a service account; empty fields are kept.
#[derive(Debug, Clone, Default)]
pub struct SvcAccountUpdate {
    pub name: String,
    pub description: String,
    pub expiry: String,
    pub policy: String,
    pub secret_key: String,
    /// "on"/"off" (or "enabled"/"disabled").
    pub status: String,
}

/// Creds are freshly issued credentials.
#[derive(Debug, Clone, Default)]
pub struct Creds {
    pub access_key: String,
    pub secret_key: String,
}

/// Permissions maps a resource (ARN or the UI key `console-ui`) to the allowed actions.
pub type Permissions = BTreeMap<String, Vec<String>>;

/// IamBackend is the port the console drives for identity, authorization and IAM administration.
#[async_trait]
pub trait IamBackend: Send + Sync {
    /// root_access_key is the access key of the root credentials.
    fn root_access_key(&self) -> String;
    /// login verifies the credentials of a built-in IAM user (the root credentials are checked by the caller).
    async fn login(&self, access_key: &str, secret_key: &str) -> BackendResult<Identity>;
    /// allowed tells whether the identity may perform the action.
    async fn allowed(&self, who: &Identity, access: &Access<'_>) -> bool;
    /// permissions derives the session permissions of the identity from its policies.
    async fn permissions(&self, who: &Identity) -> BackendResult<Permissions>;
    /// effective_policy is the JSON of the combined policy of the identity.
    async fn effective_policy(&self, who: &Identity) -> BackendResult<String>;

    async fn list_users(&self) -> BackendResult<Vec<UserEntry>>;
    async fn get_user(&self, name: &str) -> BackendResult<UserEntry>;
    async fn add_user(&self, req: &NewUser) -> BackendResult<UserEntry>;
    async fn set_user_status(&self, name: &str, enabled: bool) -> BackendResult<()>;
    /// set_user_groups makes the user a member of exactly these groups.
    async fn set_user_groups(&self, name: &str, groups: &[String]) -> BackendResult<()>;
    async fn remove_user(&self, name: &str) -> BackendResult<()>;
    async fn set_user_secret(&self, name: &str, secret_key: &str) -> BackendResult<()>;
    async fn user_policy(&self, name: &str) -> BackendResult<String>;

    async fn list_groups(&self) -> BackendResult<Vec<String>>;
    async fn get_group(&self, name: &str) -> BackendResult<GroupEntry>;
    /// add_group creates the group (when needed) and adds the members.
    async fn add_group(&self, name: &str, members: &[String]) -> BackendResult<()>;
    /// set_group_members makes exactly these users the members of the group.
    async fn set_group_members(&self, name: &str, members: &[String]) -> BackendResult<()>;
    async fn set_group_status(&self, name: &str, enabled: bool) -> BackendResult<()>;
    async fn remove_group(&self, name: &str) -> BackendResult<()>;

    async fn list_policies(&self) -> BackendResult<Vec<PolicyEntry>>;
    async fn get_policy(&self, name: &str) -> BackendResult<PolicyEntry>;
    async fn add_policy(&self, name: &str, document: &str) -> BackendResult<PolicyEntry>;
    async fn remove_policy(&self, name: &str) -> BackendResult<()>;
    async fn policy_users(&self, name: &str) -> BackendResult<Vec<String>>;
    async fn policy_groups(&self, name: &str) -> BackendResult<Vec<String>>;
    /// set_policies makes exactly these policies attached to the user or group.
    async fn set_policies(&self, entity: &str, is_group: bool, policies: &[String]) -> BackendResult<()>;

    async fn list_service_accounts(&self, parent: &str) -> BackendResult<Vec<SvcAccountEntry>>;
    async fn get_service_account(&self, access_key: &str) -> BackendResult<SvcAccountEntry>;
    async fn create_service_account(&self, req: &NewSvcAccount) -> BackendResult<Creds>;
    async fn update_service_account(&self, access_key: &str, req: &SvcAccountUpdate) -> BackendResult<()>;
    async fn delete_service_account(&self, access_key: &str) -> BackendResult<()>;
    /// service_account_parent is the owner (parent user) of a service account, valid or not.
    async fn service_account_parent(&self, access_key: &str) -> BackendResult<String>;
}
