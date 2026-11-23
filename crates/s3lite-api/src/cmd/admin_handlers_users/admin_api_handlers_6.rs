use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;
use crate::cmd::admin_handlers_users::constants::{ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE, GROUP_POLICY_MAPPINGS_FILE, IAM_ASSETS_DIR, IAM_EXPORT_FILES, MAX_IAM_IMPORT_SIZE, USER_POLICY_MAPPINGS_FILE};
use crate::cmd::admin_handlers_users::item_account::{exported_user, import_fail, import_failed, imported_session_policy, json_document, mapped_policy_names, zip_entry_json};
use crate::cmd::admin_handlers_users::service_policy::imported_service_account_opts;
use crate::cmd::admin_handlers_users::iam_import::IamImport;
use crate::cmd::admin_handlers_users::mapping::Mapping;

impl AdminAPIHandlers {
// ExportIAM - GET /api/v1/iam/export: all IAM info as a zipped file
    pub(crate) async fn export_iam(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::EXPORT_IAM_ACTION).await?;
        // The zip of the IAM documents, written whole: a failing file gives an error reply, not a broken zip.
        let mut zip_writer = ZipBuf::new();
        for file in IAM_EXPORT_FILES {
            let iam_file = path_join(&[IAM_ASSETS_DIR, file]);
            let data = self.iam_export_data(&call.ctx, file).await.map_err(|error| call.fail_api(export_error(&call.ctx, &error, &iam_file, "")))?;
            zip_writer.add(&iam_file, 0o600, Timestamp::now(), &data).expect("a zip in memory takes a file");
        }
        Ok(zip_writer.into_reply().expect("a zip in memory is finished"))
    }

/// The JSON document of one file of [`IAM_EXPORT_FILES`] (the last of them, the mappings of the STS users, is the one that
    /// no other name matches).
    pub(super) async fn iam_export_data(&self, ctx: &Ctx, file: &str) -> Result<Vec<u8>> {
        let iam = &self.app.iam.iam_sys;
        match file {
            ALL_POLICIES_FILE => iam.list_policies(ctx, "").await.inspect_err(|error| admin_log_if(ctx, error, &[])).map(|policies| json_document(&policies)),
            ALL_USERS_FILE => self.exported_users(ctx).await.map(|users| json_document(&users)),
            ALL_GROUPS_FILE => {
                let mut groups: HashMap<String, GroupInfo> = HashMap::new();
                self.app.iam.store().load_groups(ctx, &mut groups).await.map(|()| json_document(&groups))
            }
            ALL_SVC_ACCTS_FILE => self.exported_service_accounts(ctx).await.map(|accounts| json_document(&accounts)),
            USER_POLICY_MAPPINGS_FILE => self.exported_mappings(ctx, REG_USER, false).await.map(|mappings| json_document(&mappings)),
            GROUP_POLICY_MAPPINGS_FILE => self.exported_mappings(ctx, REG_USER, true).await.map(|mappings| json_document(&mappings)),
            _ => self.exported_mappings(ctx, STS_USER, false).await.map(|mappings| json_document(&mappings)),
        }
    }

/// The built-in users with their secret keys and the status the credential has now.
    pub(super) async fn exported_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::AddOrUpdateUserReq>> {
        let mut user_identities: HashMap<String, UserIdentity> = HashMap::new();
        self.app.iam.store().load_users(ctx, REG_USER, &mut user_identities).await.map(|()| user_identities.iter().map(|(user, uid)| (user.clone(), exported_user(uid))).collect())
    }

/// The service accounts as the site replication creation requests, without the account of the replication itself.
    pub(super) async fn exported_service_accounts(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::SRSvcAccCreate>> {
        let mut service_accounts: HashMap<String, UserIdentity> = HashMap::new();
        self.app.iam.store().load_users(ctx, SVC_USER, &mut service_accounts).await.and_then(|()| {
            // The stored record only: this server's cache may not have heard of an edit made through another server.
            service_accounts
                .iter()
                .filter(|(user, _)| **user != SITE_REPLICATOR_SVC_ACC)
                .map(|(user, acc)| service_account_snapshot(&self.auth(), acc.clone()).map(|snapshot| (user.clone(), snapshot)))
                .collect()
        })
    }

/// The policy mappings of the users or the groups of one user type.
    pub(super) async fn exported_mappings(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool) -> Result<HashMap<String, MappedPolicy>> {
        let policy_map = MappedPolicyMap::new();
        self.app.iam.store().load_mapped_policies(ctx, user_type, is_group, &policy_map).await.map(|()| mapped_policies_to_map(&policy_map))
    }
}

impl AdminAPIHandlers {
// ImportIAMV2 - PUT /api/v1/iam/import: imports all IAM info (a zip) and reports what it did
    pub(crate) async fn import_iamv2(&self, mut call: AdminCall) -> AdminResult {
        // Validate signature, permissions and get current object layer instance.
        call.auth(policy::IMPORT_IAM_ACTION).await?;
        let mut zr = call.body(MAX_IAM_IMPORT_SIZE).await.and_then(|data| ZipIn::new(data.to_vec()).map_err(|_| call.fail(ERR_INVALID_REQUEST)))?;
        let mut res = IamImport::default();

        self.import_policies(&call, &mut zr, &mut res).await?;
        self.import_users(&call, &mut zr, &mut res).await?;
        self.import_groups(&call, &mut zr, &mut res).await?;
        self.import_service_accounts(&call, &mut zr, &mut res).await?;
        for mapping in [Mapping::User, Mapping::Group, Mapping::Sts] {
            self.import_mappings(&call, &mut zr, mapping, &mut res).await?;
        }

        let iamr = admin_types::ImportIAMResult { skipped: res.skipped, removed: res.removed, added: res.added, failed: res.failed, ..Default::default() };
        call.ok_json(&iamr)
    }

/// Imports the policies: the whole file is validated first, an empty policy removes the policy.
    pub(super) async fn import_policies(&self, call: &AdminCall, zr: &mut ZipIn, res: &mut IamImport) -> std::result::Result<(), AdminErr> {
        let file = ALL_POLICIES_FILE;
        let Some(policy_documents) = zip_entry_json::<HashMap<String, serde_json::Value>>(call, zr, file)? else {
            return Ok(());
        };
        // Validate the entire policy file before applying any entries. Keep
        // legacy semantic validation, but never discard unknown wire fields.
        let mut all_policies: HashMap<String, policy::Policy> = HashMap::with_capacity(policy_documents.len());
        for (policy_name, document) in policy_documents.iter() {
            let parsed = parse_policy_snapshot_bytes(document.to_string().as_bytes()).map_err(|error| import_fail(call, ERR_ADMIN_CONFIG_BAD_JSON, &error, file, policy_name))?;
            all_policies.insert(policy_name.clone(), parsed);
        }
        for (policy_name, pol) in all_policies.iter() {
            let result = if pol.is_blank() {
                res.removed.policies.push(policy_name.clone());
                self.app.iam.iam_sys.delete_policy(&call.ctx, policy_name, true).await
            } else {
                res.added.policies.push(policy_name.clone());
                self.app.iam.iam_sys.set_policy(&call.ctx, policy_name, pol.clone()).await.map(|_| ())
            };
            result.map_err(|error| import_failed(call, &error, file, policy_name))?;
        }
        Ok(())
    }

/// Imports the built-in users; the failures of single users are reported in the result.
    pub(super) async fn import_users(&self, call: &AdminCall, zr: &mut ZipIn, res: &mut IamImport) -> std::result::Result<(), AdminErr> {
        let file = ALL_USERS_FILE;
        let Some(user_accts) = zip_entry_json::<HashMap<String, admin_types::AddOrUpdateUserReq>>(call, zr, file)? else {
            return Ok(());
        };
        for (access_key, ureq) in user_accts.iter() {
            self.check_imported_user(call, access_key).await?;
            match self.app.iam.iam_sys.create_user(&call.ctx, access_key, ureq.clone()).await {
                Err(err) => res.failed.users.push(admin_types::IAMErrEntity { name: access_key.clone(), error: err.into(), ..Default::default() }),
                Ok(_) => res.added.users.push(access_key.clone()),
            }
        }
        Ok(())
    }

/// An imported user must not be the root credential, a temporary credential or a service account, and a new one
    /// has no spaces at the begin and the end of its access key.
    pub(super) async fn check_imported_user(&self, call: &AdminCall, access_key: &str) -> std::result::Result<(), AdminErr> {
        // TODO(port): Go passes the (nil) shadowed `err` to importErrorWithAPIErr
        let nil_err = "<nil>";
        // Not allowed to add a user with same access key as root credential
        if access_key == self.app.iam.active_cred.read().access_key {
            return Err(import_fail(call, ERR_ADD_USER_INVALID_ARGUMENT, nil_err, ALL_USERS_FILE, access_key));
        }
        let (user, exists) = self.app.iam.iam_sys.get_user(&call.ctx, access_key).await;
        if exists && (user.credentials.is_temp() || user.credentials.is_service_account()) {
            // Updating STS credential is not allowed, and this API does not
            // support updating service accounts.
            return Err(import_fail(call, ERR_ADD_USER_INVALID_ARGUMENT, nil_err, ALL_USERS_FILE, access_key));
        }
        // Check if accessKey has beginning and end space characters, this only applies to new users.
        if !exists && has_space_be(access_key) {
            return Err(import_fail(call, ERR_ADMIN_RESOURCE_INVALID_ARGUMENT, nil_err, ALL_USERS_FILE, access_key));
        }
        Ok(())
    }

/// Imports the groups with their members and status.
    pub(super) async fn import_groups(&self, call: &AdminCall, zr: &mut ZipIn, res: &mut IamImport) -> std::result::Result<(), AdminErr> {
        let file = ALL_GROUPS_FILE;
        let Some(grp_infos) = zip_entry_json::<HashMap<String, GroupInfo>>(call, zr, file)? else {
            return Ok(());
        };
        for (group, grp_info) in grp_infos.iter() {
            // Check if group already exists; if it does not, the group must not have beginning and end space characters.
            if let Err(gerr) = self.app.iam.iam_sys.get_group_description(group).await
                && err_eq!(gerr, IamError::NoSuchGroup)
                && has_space_be(group)
            {
                return Err(import_fail(call, ERR_ADMIN_RESOURCE_INVALID_ARGUMENT, &gerr, file, group));
            }
            match self.import_group(&call.ctx, group, grp_info).await {
                Err(gerr) => res.failed.groups.push(admin_types::IAMErrEntity { name: group.clone(), error: gerr.into(), ..Default::default() }),
                Ok(()) => res.added.groups.push(group.clone()),
            }
        }
        Ok(())
    }

pub(super) async fn import_group(&self, ctx: &Ctx, group: &str, grp_info: &GroupInfo) -> Result<()> {
        let iam = &self.app.iam.iam_sys;
        iam.add_users_to_group(ctx, group, grp_info.members.clone()).await?;
        match grp_info.status.as_str() {
            STATUS_DISABLED => iam.set_group_status(ctx, group, false).await.map(|_| ()),
            STATUS_ENABLED => iam.set_group_status(ctx, group, true).await.map(|_| ()),
            _ => Ok(()),
        }
    }

/// Imports the service accounts: an existing one is removed first for a clean import.
    pub(super) async fn import_service_accounts(&self, call: &AdminCall, zr: &mut ZipIn, res: &mut IamImport) -> std::result::Result<(), AdminErr> {
        let file = ALL_SVC_ACCTS_FILE;
        let Some(mut service_acct_reqs) = zip_entry_json::<HashMap<String, admin_types::SRSvcAccCreate>>(call, zr, file)? else {
            return Ok(());
        };
        // Validations for LDAP enabled deployments.
        if self.app.iam.iam_sys.ldap_config().read().enabled() {
            let (skipped_access_keys, err) = self.app.iam.iam_sys.normalize_ldap_access_keypairs(&call.ctx, &mut service_acct_reqs).await;
            res.skipped.service_accounts.extend(skipped_access_keys);
            if let Some(err) = err {
                return Err(import_failed(call, &err, file, ""));
            }
        }
        for (user, svc_acct_req) in service_acct_reqs.iter().filter(|(user, _)| !res.skipped.service_accounts.contains(user)) {
            let sp = imported_session_policy(call, svc_acct_req, user)?;
            // service account access key cannot have space characters
            // beginning and end of the string.
            if has_space_be(&svc_acct_req.access_key) {
                return Err(call.fail(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT));
            }
            self.remove_existing_service_account(call, svc_acct_req, user).await?;
            let options = imported_service_account_opts(user, svc_acct_req, sp);
            match self.app.iam.iam_sys.new_service_account(&call.ctx, &svc_acct_req.parent, svc_acct_req.groups.clone(), options).await {
                Err(err) => res.failed.service_accounts.push(admin_types::IAMErrEntity { name: user.clone(), error: err.into(), ..Default::default() }),
                Ok(_) => res.added.service_accounts.push(user.clone()),
            }
        }
        Ok(())
    }

/// If the service account exists, it is removed to ensure a clean import.
    pub(super) async fn remove_existing_service_account(&self, call: &AdminCall, svc_acct_req: &admin_types::SRSvcAccCreate, user: &str) -> std::result::Result<(), AdminErr> {
        let iam = &self.app.iam.iam_sys;
        match iam.get_service_account(&call.ctx, &svc_acct_req.access_key).await {
            Err(error) if err_eq!(error, IamError::NoSuchServiceAccount) => return Ok(()),
            Err(error) => return Err(import_failed(call, &error, ALL_SVC_ACCTS_FILE, user)),
            Ok(_) => {}
        }
        iam.delete_service_account(&call.ctx, &svc_acct_req.access_key, true).await.map_err(|error| {
            let del_err = anyhow!("failed to delete existing service account ({}) before importing it: {}", svc_acct_req.access_key, error);
            import_failed(call, &del_err, ALL_SVC_ACCTS_FILE, user)
        })
    }

/// Imports the policy mappings of the users, the groups or the STS users.
    pub(super) async fn import_mappings(&self, call: &AdminCall, zr: &mut ZipIn, kind: Mapping, res: &mut IamImport) -> std::result::Result<(), AdminErr> {
        let file = kind.file();
        let Some(mut mappings) = zip_entry_json::<HashMap<String, MappedPolicy>>(call, zr, file)? else {
            return Ok(());
        };
        // Validations for LDAP enabled deployments.
        if kind.normalized_with_ldap() && self.app.iam.iam_sys.ldap_config().read().enabled() {
            let skipped_dn = self.app.iam.iam_sys.normalize_ldap_mapping_import(&call.ctx, kind.is_group(), &mut mappings).await.map_err(|err| import_failed(call, &err, file, ""))?;
            res.skipped_names(kind).extend(skipped_dn);
        }
        for (name, pm) in mappings.iter() {
            if res.skipped_names(kind).contains(name) {
                continue;
            }
            if kind.rejects_temp_users() {
                self.check_not_temp_user(call, file, name)?;
            }
            let names = mapped_policy_names(&pm.policies);
            match self.app.iam.iam_sys.policy_db_set(&call.ctx, MappedPolicyKey { name, user_type: kind.user_type(), is_group: kind.is_group() }, &pm.policies).await {
                Err(err) => res.failed_mappings(kind).push(admin_types::IAMErrPolicyEntity { name: name.clone(), policies: names, error: err.into(), ..Default::default() }),
                Ok(_) => res.added_mappings(kind).push(HashMap::from([(name.clone(), names)])),
            }
        }
        Ok(())
    }

/// Disallows setting a policy mapping if the user is a temporary user.
    pub(super) fn check_not_temp_user(&self, call: &AdminCall, file: &str, user: &str) -> std::result::Result<(), AdminErr> {
        let is_temp = match self.app.iam.iam_sys.is_temp_user(user) {
            Ok((ok, _)) => ok,
            Err(error) if err_eq!(error, IamError::NoSuchUser) => false,
            Err(error) => return Err(import_failed(call, &error, file, user)),
        };
        if is_temp {
            return Err(import_failed(call, &IamError::IAMActionNotAllowed, file, user));
        }
        Ok(())
    }
}
