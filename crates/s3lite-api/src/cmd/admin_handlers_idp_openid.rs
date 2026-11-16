//! PORT OF go-src/cmd/admin-handlers-idp-openid.go (248 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::madmin;
use crate::s3_client::pkg::set;
use crate::internal::http as xhttp;
use crate::pkg::policy;

pub const dummyRoleARN: &str = "dummy-internal";

impl adminAPIHandlers {
    // ListAccessKeysOpenIDBulk - GET /minio/admin/v3/idp/openid/list-access-keys-bulk
    pub async fn ListAccessKeysOpenIDBulk(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = r.Context();

        // Get current object layer instance.
        let objectAPI = newObjectLayerFn();
        if objectAPI.is_none() || self.app.notify.notification_sys.is_none() {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }

        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth(), &ctx, r, "").await;
        if s3Err != ErrNone {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(s3Err), &r.URL);
            return;
        }

        if !self.app.iam.iam_sys.OpenIDConfig.read().Enabled {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAdminOpenIDNotEnabled), &r.URL);
            return;
        }

        let mut userList: Vec<String> = r.Form.get("users").cloned().unwrap_or_default();
        let isAll = r.Form.Get("all") == "true";
        let mut selfOnly = !isAll && userList.len() == 0;
        let mut cfgName = r.Form.Get("configName");
        let allConfigs = r.Form.Get("allConfigs") == "true";
        if cfgName == "" && !allConfigs {
            cfgName = madmin::Default.to_string();
        }

        if isAll && userList.len() > 0 {
            // This should be checked on client side, so return generic error
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrInvalidRequest), &r.URL);
            return;
        }

        // Empty DN list and not self, list access keys for all users
        if isAll {
            if !self.app.iam.iam_sys.IsAllowed(policy::Args {
                AccountName: cred.AccessKey.clone(),
                Groups: cred.Groups.clone(),
                Action: policy::ListUsersAdminAction.into(),
                ConditionValues: getConditionValues(r, "", &cred),
                IsOwner: owner,
                Claims: cred.Claims.clone(),
                ..Default::default()
            }).await {
                writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAccessDenied), &r.URL);
                return;
            }
        } else if userList.len() == 1 && userList[0] == cred.ParentUser {
            selfOnly = true;
        }

        if !self.app.iam.iam_sys.IsAllowed(policy::Args {
            AccountName: cred.AccessKey.clone(),
            Groups: cred.Groups.clone(),
            Action: policy::ListServiceAccountsAdminAction.into(),
            ConditionValues: getConditionValues(r, "", &cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            DenyOnly: selfOnly,
            ..Default::default()
        }).await {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAccessDenied), &r.URL);
            return;
        }

        if selfOnly && userList.len() == 0 {
            let mut selfDN = cred.AccessKey.clone();
            if cred.ParentUser != "" {
                selfDN = cred.ParentUser.clone();
            }
            userList.push(selfDN);
        }

        let listType = r.Form.Get("listType");
        let listSTSKeys: bool;
        let listServiceAccounts: bool;
        match listType.as_str() {
            madmin::AccessKeyListUsersOnly => {
                listSTSKeys = false;
                listServiceAccounts = false;
            }
            madmin::AccessKeyListSTSOnly => {
                listSTSKeys = true;
                listServiceAccounts = false;
            }
            madmin::AccessKeyListSvcaccOnly => {
                listSTSKeys = false;
                listServiceAccounts = true;
            }
            madmin::AccessKeyListAll => {
                listSTSKeys = true;
                listServiceAccounts = true;
            }
            _ => {
                let err = anyhow!("invalid list type");
                writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErrWithErr(ErrInvalidRequest, Some(&err)), &r.URL);
                return;
            }
        }

        let s = self.app.cfg.server_config.read().clone().unwrap_or_default();
        let mut roleArnMap: HashMap<String, String> = HashMap::new();
        // Map of configs to a map of users to their access keys
        let mut cfgToUsersMap: HashMap<String, HashMap<String, madmin::OpenIDUserAccessKeys>> = HashMap::new();
        let configs = match self.app.iam.iam_sys.OpenIDConfig.read().GetConfigList(&s) {
            Ok(c) => c,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };
        for config in configs.iter() {
            if !allConfigs && cfgName != config.Name {
                continue;
            }
            let mut arn = dummyRoleARN.to_string();
            if config.RoleARN != "" {
                arn = config.RoleARN.clone();
            }
            roleArnMap.insert(arn, config.Name.clone());
            let newResp: HashMap<String, madmin::OpenIDUserAccessKeys> = HashMap::new();
            cfgToUsersMap.insert(config.Name.clone(), newResp);
        }
        if roleArnMap.len() == 0 {
            writeErrorResponseJSON(&ctx, w, errorCodes.ToAPIErr(ErrAdminNoSuchConfigTarget), &r.URL);
            return;
        }

        let userSet = set::CreateStringSet(userList.clone());
        let accessKeys = match self.app.iam.iam_sys.ListAllAccessKeys(&ctx).await {
            Ok(k) => k,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };

        for accessKey in accessKeys.iter() {
            // Filter out any disqualifying access keys
            if !accessKey.Claims.contains_key(subClaim) {
                continue; // OpenID access keys must have a sub claim
            }
            if (!listSTSKeys && !accessKey.IsServiceAccount()) || (!listServiceAccounts && accessKey.IsServiceAccount()) {
                continue; // skip if not the type we want
            }
            let arn: String;
            match accessKey.Claims.get(roleArnClaim).and_then(|v| v.as_str()) {
                Some(a) => {
                    arn = a.to_string();
                }
                None => {
                    if !accessKey.Claims.contains_key(&iamPolicyClaimNameOpenID()) {
                        continue; // skip if no roleArn and no policy claim
                    }
                    // claim-based provider is in the roleArnMap under dummy ARN
                    arn = dummyRoleARN.to_string();
                }
            }
            let matchingCfgName = match roleArnMap.get(&arn) {
                Some(n) => n.clone(),
                None => {
                    continue; // skip if not part of the target config
                }
            };
            let mut id = String::new();
            let idClaim = self.app.iam.iam_sys.OpenIDConfig.read().GetUserIDClaim(&matchingCfgName);
            if idClaim != "" {
                id = accessKey.Claims.get(&idClaim).and_then(|v| v.as_str()).unwrap_or("").to_string();
            }
            if !userSet.IsEmpty() && !userSet.Contains(&accessKey.ParentUser) && !userSet.Contains(&id) {
                continue; // skip if not in the user list
            }
            let existing = cfgToUsersMap.get(&matchingCfgName).and_then(|m| m.get(&accessKey.ParentUser)).cloned();

            // Add new user to map if not already present
            let mut openIDUserAccessKeys = match existing {
                Some(o) => o,
                None => {
                    let mut readableClaim = String::new();
                    let rc = self.app.iam.iam_sys.OpenIDConfig.read().GetUserReadableClaim(&matchingCfgName);
                    if rc != "" {
                        readableClaim = accessKey.Claims.get(&rc).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    }
                    madmin::OpenIDUserAccessKeys {
                        SrvAccessKey: accessKey.ParentUser.clone(),
                        ID: id.clone(),
                        ReadableName: readableClaim,
                        ..Default::default()
                    }
                }
            };
            let svcAccInfo = madmin::ServiceAccountInfo {
                AccessKey: accessKey.AccessKey.clone(),
                Expiration: Some(accessKey.Expiration),
                ..Default::default()
            };
            if accessKey.IsServiceAccount() {
                openIDUserAccessKeys.ServiceAccounts.push(svcAccInfo);
            } else {
                openIDUserAccessKeys.STSKeys.push(svcAccInfo);
            }
            cfgToUsersMap.entry(matchingCfgName.clone()).or_default().insert(accessKey.ParentUser.clone(), openIDUserAccessKeys);
        }

        // Convert map to slice and sort
        let mut resp: Vec<madmin::ListAccessKeysOpenIDResp> = Vec::with_capacity(cfgToUsersMap.len());
        for (cfgName, usersMap) in cfgToUsersMap.iter() {
            let mut users: Vec<madmin::OpenIDUserAccessKeys> = Vec::with_capacity(usersMap.len());
            for user in usersMap.values() {
                users.push(user.clone());
            }
            users.sort_by(|a, b| a.SrvAccessKey.cmp(&b.SrvAccessKey));
            resp.push(madmin::ListAccessKeysOpenIDResp {
                ConfigName: cfgName.clone(),
                Users: users,
            });
        }
        resp.sort_by(|a, b| a.ConfigName.cmp(&b.ConfigName));

        let data = match serde_json::to_vec(&resp) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, anyhow::Error::from(err)), &r.URL);
                return;
            }
        };

        let encryptedData = match madmin::EncryptData(&cred.SecretKey, &data) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponseJSON(&ctx, w, toAdminAPIErr(&ctx, err), &r.URL);
                return;
            }
        };

        writeSuccessResponseJSON(w, &encryptedData);
    }
}
