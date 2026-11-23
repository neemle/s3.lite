
pub(super) const CLIENT_ID: &str = "claim-client";

pub(super) const ROLE_CLIENT_ID: &str = "role-client";

pub(super) const GHOST_CLIENT_ID: &str = "ghost-client";

pub(super) const BROKEN_CLIENT_ID: &str = "broken-client";

pub(super) const DENY_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["sts:AssumeRoleWithWebIdentity"],"Resource":["*"]}]}"#;
