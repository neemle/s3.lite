//! Canned policy operations and policy attachments of the IAM adapter.
use super::iam::IamSysBackend;
use super::iam_authz::policy_json;
use s3lite_api::cmd::{hasSpaceBE, parsePolicyStrictBytes};
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::PolicyEntry;
use s3lite_api::admin_types;

fn missing(items: &[String], have: &[String]) -> Vec<String> {
    items.iter().filter(|i| !have.contains(i)).cloned().collect()
}

fn dedup(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in items.iter().filter(|i| !i.is_empty()) {
        if !out.contains(i) {
            out.push(i.clone());
        }
    }
    out
}

impl IamSysBackend {
    pub(super) async fn policies_list(&self) -> BackendResult<Vec<PolicyEntry>> {
        let all = self.iam.iam_sys.ListPolicies(&self.ctx, "").await.map_err(|e| self.err(&e))?;
        let mut out = Vec::with_capacity(all.len());
        for (name, p) in all.iter() {
            out.push(PolicyEntry { name: name.clone(), document: policy_json(p)? });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub(super) fn policy_get(&self, name: &str) -> BackendResult<PolicyEntry> {
        let info = self.iam.iam_sys.InfoPolicy(name).map_err(|e| self.err(&e))?;
        let doc: serde_json::Value = serde_json::from_slice(&info.Policy).unwrap_or_default();
        let document = serde_json::to_string_pretty(&doc).unwrap_or_default();
        Ok(PolicyEntry { name: name.to_string(), document })
    }

    pub(super) async fn policy_add(&self, name: &str, document: &str) -> BackendResult<PolicyEntry> {
        if name.is_empty() || hasSpaceBE(name) || name.contains(',') {
            return Err(BackendError::bad_request("invalid policy name"));
        }
        let p = parsePolicyStrictBytes(document.as_bytes()).map_err(|e| BackendError::bad_request(format!("invalid policy: {e}")))?;
        if p.Version.is_empty() {
            return Err(BackendError::bad_request("the policy Version must not be empty"));
        }
        self.iam.iam_sys.SetPolicy(&self.ctx, name, p).await.map_err(|e| self.err(&e))?;
        self.policy_get(name)
    }

    pub(super) async fn policy_remove(&self, name: &str) -> BackendResult<()> {
        self.iam.iam_sys.DeletePolicy(&self.ctx, name, true).await.map_err(|e| self.err(&e))
    }

    /// policy_entities lists the users and the groups a policy is attached to.
    pub(super) async fn policy_entities(&self, name: &str) -> BackendResult<(Vec<String>, Vec<String>)> {
        self.policy_get(name)?;
        let q = admin_types::PolicyEntitiesQuery { Policy: vec![name.to_string()], ..Default::default() };
        let res = self.iam.iam_sys.QueryPolicyEntities(&self.ctx, q).await.map_err(|e| self.err(&e))?;
        let found = res.PolicyMappings.iter().find(|m| m.Policy == name);
        let (mut users, mut groups) = found.map(|m| (m.Users.clone(), m.Groups.clone())).unwrap_or_default();
        users.sort();
        groups.sort();
        Ok((users, groups))
    }

    async fn attach(&self, entity: &str, is_group: bool, attach: bool, policies: Vec<String>) -> BackendResult<()> {
        let mut req = admin_types::PolicyAssociationReq { Policies: policies, ..Default::default() };
        if is_group {
            req.Group = entity.to_string();
        } else {
            req.User = entity.to_string();
        }
        self.iam.iam_sys.PolicyDBUpdateBuiltin(&self.ctx, attach, req).await.map(|_| ()).map_err(|e| self.err(&e))
    }

    /// policies_set attaches/detaches policies so that exactly the wanted ones are attached to the entity.
    pub(super) async fn policies_set(&self, entity: &str, is_group: bool, policies: &[String]) -> BackendResult<()> {
        let want = dedup(policies);
        let have = if is_group { self.group_get(entity).await?.policies } else { self.user_get(entity).await?.policies };
        let (add, drop) = (missing(&want, &have), missing(&have, &want));
        for p in &add {
            self.policy_get(p)?;
        }
        if !add.is_empty() {
            self.attach(entity, is_group, true, add).await?;
        }
        if !drop.is_empty() {
            self.attach(entity, is_group, false, drop).await?;
        }
        Ok(())
    }
}
