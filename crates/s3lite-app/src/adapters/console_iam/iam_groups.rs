//! Group operations of the IAM adapter.
use super::iam::{root_access_key, IamSysBackend};
use super::iam_users::csv;
use s3lite_api::cmd::{app, hasSpaceBE};
use s3lite_console::console::backend::{BackendError, BackendResult};
use s3lite_console::console::iam_port::GroupEntry;

fn missing(items: &[String], have: &[String]) -> Vec<String> {
    items.iter().filter(|i| !have.contains(i)).cloned().collect()
}

impl IamSysBackend {
    pub(super) async fn groups_list(&self) -> BackendResult<Vec<String>> {
        let mut groups = app().iam.iam_sys.ListGroups(&self.ctx).await.map_err(|e| self.err(&e))?;
        groups.sort();
        Ok(groups)
    }

    pub(super) async fn group_get(&self, name: &str) -> BackendResult<GroupEntry> {
        let g = app().iam.iam_sys.GetGroupDescription(name).await.map_err(|e| self.err(&e))?;
        let mut members = g.Members.clone();
        members.sort();
        let status = if g.Status.is_empty() { "enabled".to_string() } else { g.Status.clone() };
        Ok(GroupEntry { name: name.to_string(), status, members, policies: csv(&g.Policy) })
    }

    /// check_members requires every member to be an existing regular user.
    async fn check_members(&self, members: &[String]) -> BackendResult<()> {
        for m in members {
            let (u, ok) = app().iam.iam_sys.GetUser(&self.ctx, m).await;
            let regular = ok && !u.Credentials.IsTemp() && !u.Credentials.IsServiceAccount();
            if *m == root_access_key() || !regular {
                return Err(BackendError::not_found(format!("the user {} does not exist", m)));
            }
        }
        Ok(())
    }

    pub(super) async fn group_add(&self, name: &str, members: &[String]) -> BackendResult<()> {
        if name.is_empty() || hasSpaceBE(name) {
            return Err(BackendError::bad_request("invalid group name"));
        }
        self.check_members(members).await?;
        app().iam.iam_sys.AddUsersToGroup(&self.ctx, name, members.to_vec()).await.map(|_| ()).map_err(|e| self.err(&e))
    }

    /// group_set_members diffs the members of an existing group against the wanted members.
    pub(super) async fn group_set_members(&self, name: &str, members: &[String]) -> BackendResult<()> {
        let have = self.group_get(name).await?.members;
        let add = missing(members, &have);
        self.check_members(&add).await?;
        if !add.is_empty() {
            app().iam.iam_sys.AddUsersToGroup(&self.ctx, name, add).await.map_err(|e| self.err(&e))?;
        }
        let drop = missing(&have, members);
        if !drop.is_empty() {
            let (_, res) = app().iam.iam_sys.RemoveUsersFromGroup(&self.ctx, name, drop).await;
            res.map_err(|e| self.err(&e))?;
        }
        Ok(())
    }

    pub(super) async fn group_set_status(&self, name: &str, enabled: bool) -> BackendResult<()> {
        app().iam.iam_sys.SetGroupStatus(&self.ctx, name, enabled).await.map(|_| ()).map_err(|e| self.err(&e))
    }

    /// group_remove deletes an empty group (a group with members must be emptied first, as in s3.lite).
    pub(super) async fn group_remove(&self, name: &str) -> BackendResult<()> {
        self.group_get(name).await?;
        let (_, res) = app().iam.iam_sys.RemoveUsersFromGroup(&self.ctx, name, Vec::new()).await;
        res.map_err(|e| self.err(&e))
    }
}
