//! Identity and authorization of the IAM adapter: console login of IAM users, policy evaluation for the
//! session identity and the session permissions derived from the user's policies.
use s3lite_api::cmd::app;
use super::iam::{constant_time_eq, IamSysBackend};
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::*;
use s3lite_api::pkg::policy;

const CONSOLE_UI: &str = "console-ui";
const ALL_RESOURCES: &str = "arn:aws:s3:::*";
pub(super) const OWNER_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:*","kms:*","s3:*"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// owner_permissions are the permissions of the root credentials: everything.
pub(super) fn owner_permissions() -> Permissions {
    let mut m = Permissions::new();
    m.insert(CONSOLE_UI.to_string(), vec!["admin:*".into(), "s3:*".into(), "kms:*".into()]);
    m.insert(ALL_RESOURCES.to_string(), vec!["s3:*".into()]);
    m
}

/// push_unique adds an action to the list of a resource once.
fn push_unique(m: &mut Permissions, resource: &str, action: &str) {
    let list = m.entry(resource.to_string()).or_default();
    if !list.iter().any(|a| a == action) {
        list.push(action.to_string());
    }
}

/// statement_permissions adds the actions of one Allow statement: admin and kms actions belong to the console
/// UI, s3 actions to each resource of the statement (all buckets when it names none).
fn statement_permissions(m: &mut Permissions, st: &policy::Statement) {
    let resources: Vec<String> = st.Resources.iter().map(|r| r.to_string()).collect();
    for action in st.Actions.iter() {
        let a = action.as_str();
        if a.starts_with("s3:") && !resources.is_empty() {
            resources.iter().for_each(|r| push_unique(m, r, a));
        } else if a.starts_with("s3:") {
            push_unique(m, ALL_RESOURCES, a);
        } else {
            push_unique(m, CONSOLE_UI, a);
        }
    }
}

/// permissions_of derives the session permissions from the allow statements of a policy (explicit denies are
/// enforced when the operations run, not shown here).
pub(super) fn permissions_of(p: &policy::Policy) -> Permissions {
    let mut m = Permissions::new();
    for st in p.Statements.iter().filter(|s| s.Effect == policy::Allow) {
        statement_permissions(&mut m, st);
    }
    m
}

impl IamSysBackend {
    /// user_login verifies the secret of a built-in IAM user (STS and service accounts cannot log in).
    pub(super) async fn user_login(&self, access_key: &str, secret_key: &str) -> BackendResult<Identity> {
        if !app().iam.iam_sys.Initialized() {
            return Err(BackendError::new(503, "IAM is not initialized yet, please try again"));
        }
        let (u, ok) = app().iam.iam_sys.GetUser(&self.ctx, access_key).await;
        let c = &u.Credentials;
        let valid = ok && !c.IsTemp() && !c.IsServiceAccount() && c.IsValid();
        if !valid || !constant_time_eq(secret_key, &c.SecretKey) {
            return Err(BackendError::unauthorized("invalid Login"));
        }
        Ok(Identity { access_key: access_key.to_string(), owner: false, secret_key: String::new() })
    }

    /// groups_of lists the groups of an IAM user.
    pub(super) async fn groups_of(&self, access_key: &str) -> Vec<String> {
        match app().iam.iam_sys.GetUserInfo(&self.ctx, access_key).await {
            Ok(info) => info.MemberOf,
            Err(_) => Vec::new(),
        }
    }

    /// is_allowed evaluates the policies of the identity (the owner is always allowed).
    pub(super) async fn is_allowed(&self, who: &Identity, access: &Access<'_>) -> bool {
        if who.owner {
            return true;
        }
        let args = policy::Args {
            AccountName: who.access_key.clone(),
            Groups: self.groups_of(&who.access_key).await,
            Action: policy::Action::from(access.action),
            BucketName: access.bucket.to_string(),
            ObjectName: access.object.to_string(),
            DenyOnly: access.deny_only,
            ..Default::default()
        };
        app().iam.iam_sys.IsAllowed(args).await
    }

    /// combined_policy merges the policies of a user and of its groups.
    pub(super) async fn combined_policy(&self, access_key: &str) -> BackendResult<policy::Policy> {
        let groups = self.groups_of(access_key).await;
        let names = app().iam.iam_sys.PolicyDBGet(access_key, &groups).await.map_err(|e| self.err(&e))?;
        if names.is_empty() {
            return Ok(policy::Policy::default());
        }
        app().iam.iam_sys.GetCombinedPolicy(&names).await.map_err(|e| self.err(&e))
    }

    pub(super) async fn session_permissions(&self, who: &Identity) -> BackendResult<Permissions> {
        if who.owner {
            return Ok(owner_permissions());
        }
        Ok(permissions_of(&self.combined_policy(&who.access_key).await?))
    }

    pub(super) async fn identity_policy(&self, who: &Identity) -> BackendResult<String> {
        if who.owner {
            return Ok(OWNER_POLICY.to_string());
        }
        policy_json(&self.combined_policy(&who.access_key).await?)
    }
}

/// policy_json renders a policy document.
pub(super) fn policy_json(p: &policy::Policy) -> BackendResult<String> {
    serde_json::to_string_pretty(p).map_err(|e| BackendError::internal(format!("unable to encode the policy: {}", e)))
}
