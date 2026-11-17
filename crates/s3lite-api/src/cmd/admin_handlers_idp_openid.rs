//! PORT OF go-src/cmd/admin-handlers-idp-openid.go (248 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use super::rest_kit::{AdminCall, AdminErr, AdminResult, parent_or_self};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;

pub const dummyRoleARN: &str = "dummy-internal";

type Failable<T> = std::result::Result<T, AdminErr>;

/// The users of the access key lists, per config name.
type OpenIDUsers = HashMap<String, HashMap<String, admin_types::OpenIDUserAccessKeys>>;

impl adminAPIHandlers {
    // ListAccessKeysOpenIDBulk - GET /api/v1/openid/access-keys?listType=...[&configName=...|&allConfigs=true][&users=...|&all=true]
    pub async fn ListAccessKeysOpenIDBulk(&self, c: AdminCall) -> AdminResult {
        let (cred, owner) = c.signed().await?;
        if !self.app.iam.iam_sys.OpenIDConfig.read().Enabled {
            return Err(c.fail(ErrAdminOpenIDNotEnabled));
        }
        let userList = self.openidRequestedUsers(&c, &cred, owner).await?;
        let kinds = accessKeyListKinds(&c.form("listType")).ok_or_else(|| c.fail_api(errorCodes.ToAPIErrWithErr(ErrInvalidRequest, Some(&anyhow!("invalid list type")))))?;
        let allConfigs = c.form("allConfigs") == "true";
        let cfgName = Some(c.form("configName")).filter(|n| !n.is_empty()).unwrap_or_else(|| admin_types::Default.to_string());
        let (roleArnMap, mut cfgToUsersMap) = self.openidTargets(&c, allConfigs, &cfgName)?;
        let accessKeys = c.or_fail(self.app.iam.iam_sys.ListAllAccessKeys(&c.ctx).await)?;
        // skip the keys that are not of the type we want
        for accessKey in accessKeys.iter().filter(|k| if k.IsServiceAccount() { kinds.1 } else { kinds.0 }) {
            if let Some(matchingCfgName) = openidConfigOf(&self.app.iam.iam_sys, accessKey, &roleArnMap) {
                self.addOpenIDKey(&mut cfgToUsersMap, &matchingCfgName, accessKey, &userList);
            }
        }
        c.ok_json(&openidResponse(cfgToUsersMap))
    }

    /// The users the request lists the keys of (the caller alone without any), after the checks of what the caller may list.
    async fn openidRequestedUsers(&self, c: &AdminCall, cred: &auth::Credentials, owner: bool) -> Failable<Vec<String>> {
        let mut userList = c.r.form_values("users");
        let isAll = c.form("all") == "true";
        // This should be checked on client side, so return generic error
        if isAll && !userList.is_empty() {
            return Err(c.fail(ErrInvalidRequest));
        }
        let mut selfOnly = !isAll && userList.is_empty();
        if isAll {
            // Empty user list and not self, list access keys for all users
            if !c.is_allowed(c.args(cred, owner, policy::ListUsersAdminAction)).await {
                return Err(c.fail(ErrAccessDenied));
            }
        } else if userList.len() == 1 && userList[0] == cred.ParentUser {
            selfOnly = true;
        }
        let mut args = c.args(cred, owner, policy::ListServiceAccountsAdminAction);
        args.DenyOnly = selfOnly;
        if !c.is_allowed(args).await {
            return Err(c.fail(ErrAccessDenied));
        }
        if selfOnly && userList.is_empty() {
            userList.push(parent_or_self(cred).to_string());
        }
        Ok(userList)
    }

    /// The role ARN (the dummy one for a claim-based provider) to the name of each config asked for, and the empty user lists.
    fn openidTargets(&self, c: &AdminCall, allConfigs: bool, cfgName: &str) -> Failable<(HashMap<String, String>, OpenIDUsers)> {
        let s = self.app.cfg.server_config.read().clone().unwrap_or_default();
        let configs = c.or_fail(self.app.iam.iam_sys.OpenIDConfig.read().GetConfigList(&s))?;
        let mut roleArnMap = HashMap::new();
        let mut cfgToUsersMap = HashMap::new();
        for config in configs.iter().filter(|config| allConfigs || cfgName == config.Name) {
            let arn = Some(config.RoleARN.clone()).filter(|arn| !arn.is_empty()).unwrap_or_else(|| dummyRoleARN.to_string());
            roleArnMap.insert(arn, config.Name.clone());
            cfgToUsersMap.insert(config.Name.clone(), HashMap::new());
        }
        if roleArnMap.is_empty() {
            return Err(c.fail(ErrAdminNoSuchConfigTarget));
        }
        Ok((roleArnMap, cfgToUsersMap))
    }

    /// Adds the access key to its user of the config, unless the request names other users.
    fn addOpenIDKey(&self, cfgToUsersMap: &mut OpenIDUsers, cfgName: &str, accessKey: &auth::Credentials, userList: &[String]) {
        let openid = self.app.iam.iam_sys.OpenIDConfig.read();
        let claim = |name: String| if name.is_empty() { String::new() } else { accessKey.Claims.get(&name).and_then(|v| v.as_str()).unwrap_or_default().to_string() };
        let id = claim(openid.GetUserIDClaim(cfgName));
        if !userList.is_empty() && !userList.contains(&accessKey.ParentUser) && !userList.contains(&id) {
            return; // skip if not in the user list
        }
        let user = cfgToUsersMap.entry(cfgName.to_string()).or_default().entry(accessKey.ParentUser.clone()).or_insert_with(|| admin_types::OpenIDUserAccessKeys {
            SrvAccessKey: accessKey.ParentUser.clone(),
            ID: id.clone(),
            ReadableName: claim(openid.GetUserReadableClaim(cfgName)),
            ..Default::default()
        });
        let info = accessKeyInfo(accessKey);
        if accessKey.IsServiceAccount() {
            user.ServiceAccounts.push(info);
        } else {
            user.STSKeys.push(info);
        }
    }
}

/// The name of the config an access key belongs to: OpenID access keys have a sub claim, and a role ARN or a policy claim
/// (claim-based providers are under the dummy ARN).
fn openidConfigOf(iam: &IAMSys, accessKey: &auth::Credentials, roleArnMap: &HashMap<String, String>) -> Option<String> {
    if !accessKey.Claims.contains_key(subClaim) {
        return None;
    }
    let arn = match accessKey.Claims.get(roleArnClaim).and_then(|v| v.as_str()) {
        Some(arn) => arn.to_string(),
        None if accessKey.Claims.contains_key(&iam.iamPolicyClaimNameOpenID()) => dummyRoleARN.to_string(),
        None => return None,
    };
    roleArnMap.get(&arn).cloned()
}

/// The configs with their users, both sorted by name.
fn openidResponse(cfgToUsersMap: OpenIDUsers) -> Vec<admin_types::ListAccessKeysOpenIDResp> {
    let mut resp: Vec<_> = cfgToUsersMap
        .into_iter()
        .map(|(ConfigName, usersMap)| {
            let mut Users: Vec<_> = usersMap.into_values().collect();
            Users.sort_by(|a, b| a.SrvAccessKey.cmp(&b.SrvAccessKey));
            admin_types::ListAccessKeysOpenIDResp { ConfigName, Users }
        })
        .collect();
    resp.sort_by(|a, b| a.ConfigName.cmp(&b.ConfigName));
    resp
}
