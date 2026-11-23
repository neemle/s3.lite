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
use crate::cmd::admin_handlers_users::item_account::{account_cond_values, federated_buckets};
use crate::cmd::admin_handlers_users::service_policy::{encode_json_line, policy_indented, set_req_info_policy_name};

impl AdminAPIHandlers {
// AccountInfoHandler returns usage, permissions and other bucket metadata for incoming us
    pub(crate) async fn account_info_handler(&self, call: AdminCall) -> AdminResult {
        let object_api = call.app.infra.object_layer().expect("the route answers before its handler runs while there is no object layer");
        let (credentials, owner) = call.signed().await?;
        // Check if we are asked to return prefix usage
        let enable_prefix_usage = call.form("prefix-usage") == "true";
        let buckets = self.account_buckets(&call, &object_api).await?;
        // For derived credentials, check the parent user's permissions.
        let account_name = if credentials.is_temp() || credentials.is_service_account() { credentials.parent_user.clone() } else { credentials.access_key.clone() };
        let effective_policy = self.effective_policy_of(&call, &credentials, &account_name).await?;
        let policy_json = policy_indented(&effective_policy);
        let mut acct_info = admin_types::AccountInfo { account_name: account_name, server: object_api.backend_info(), policy: policy_json, ..Default::default() };
        acct_info.buckets = self.accessible_buckets(&call, &object_api, (&credentials, owner), (&buckets, enable_prefix_usage)).await;
        call.ok_json(&acct_info)
    }

/// The usage and access of the buckets that the caller may list, read or write.
    pub(super) async fn accessible_buckets(&self, call: &AdminCall, _object_api: &Arc<dyn ObjectLayer>, caller: (&auth::Credentials, bool), buckets: (&[BucketInfo], bool)) -> Vec<admin_types::BucketAccessInfo> {
        let (cred, owner) = caller;
        let cond_values = account_cond_values(&self.app.iam, call, cred);
        let mut infos = Vec::new();
        for bucket in buckets.0.iter() {
            let (reader, wr) = self.bucket_access(cred, owner, &cond_values, &bucket.name).await;
            if !(reader || wr) {
                continue;
            }
            // Fetch the prefix usage of the current bucket
            let prefix_usage = if buckets.1 { load_prefix_usage_from_backend(&self.app.infra, &call.ctx.to_token(), &bucket.name).await.unwrap_or_default() } else { HashMap::new() };
            infos.push(self.bucket_access_info(call, bucket, (reader, wr), prefix_usage).await);
        }
        infos
    }

/// The buckets the account listing covers: those of the DNS federation when it is configured, else of the object layer.
    pub(super) async fn account_buckets(&self, call: &AdminCall, object_api: &Arc<dyn ObjectLayer>) -> std::result::Result<Vec<BucketInfo>, AdminErr> {
        // If etcd, dns federation configured list buckets from etcd.
        if let Some(dns_config) = self.host.dns.as_ref()
            && self.app.host_ports().etcd.bucket_federation()
        {
            return federated_buckets(call, dns_config.as_ref()).await;
        }
        // Console refreshes this inventory immediately after bucket mutations.
        // A stale cached list can otherwise hide a creation or retain a deletion
        // indefinitely in the client's snapshot.
        object_api.list_buckets(&call.ctx, BucketOptions::default()).await.map_err(|error| call.fail_err(&error))
    }

/// The effective policy of the account: `consoleAdmin` for the owner, the role, claim or attached policies otherwise.
    pub(super) async fn effective_policy_of(&self, call: &AdminCall, cred: &auth::Credentials, account_name: &str) -> std::result::Result<policy::Policy, AdminErr> {
        let iam = &self.app.iam;
        if account_name == iam.active_cred.read().access_key || iam.authz_plugin().is_some() {
            // For owner account and when plugin authZ is configured always set
            // effective policy as `consoleAdmin`.
            //
            // In the latter case, we let the UI render everything, but individual
            // actions would fail if not permitted by the external authZ service.
            return Ok(policy::DEFAULT_POLICIES.iter().find(|default_policy| default_policy.name == "consoleAdmin").map(|default_policy| default_policy.definition.clone()).unwrap_or_default());
        }
        let role_arn = policy::Args { claims: cred.claims.clone(), ..Default::default() }.get_role_arn();
        let (policy_set_from_claims, has_policy_claim) = policy::get_policies_from_claims(&cred.claims, &iam.iam_sys.iam_policy_claim_name_open_id());
        let policies = if role_arn != "" {
            let (_, role_policy) = iam.iam_sys.get_role_policy(&role_arn).map_err(|error| call.fail_err(&error))?;
            new_mapped_policy(&role_policy).to_slice()
        } else if has_policy_claim {
            policy_set_from_claims.to_slice()
        } else {
            iam.iam_sys.policy_db_get(account_name, &cred.groups).await.map_err(|error| {
                admin_log_if(&call.ctx, &error, &[]);
                call.fail_err(&error)
            })?
        };
        call.or_fail(iam.iam_sys.get_combined_policy(&policies).await)
    }

/// Whether the caller may read and write the bucket (listing and location, put object).
    pub(super) async fn bucket_access(&self, cred: &auth::Credentials, owner: bool, cond_values: &HashMap<String, Vec<String>>, bucket_name: &str) -> (bool, bool) {
        let allowed = async |action: policy::Action| {
            self.app.iam.iam_sys.is_allowed(policy::Args {
                account_name: cred.access_key.clone(),
                groups: cred.groups.clone(),
                action: action,
                bucket_name: bucket_name.to_string(),
                condition_values: cond_values.clone(),
                is_owner: owner,
                object_name: "".to_string(),
                claims: cred.claims.clone(),
                ..Default::default()
            }).await
        };
        let reader = allowed(policy::LIST_BUCKET_ACTION.into()).await || allowed(policy::GET_BUCKET_LOCATION_ACTION.into()).await;
        (reader, allowed(policy::PUT_OBJECT_ACTION.into()).await)
    }

/// The usage, configuration and access of one bucket of the account.
    pub(super) async fn bucket_access_info(&self, call: &AdminCall, bucket: &BucketInfo, access: (bool, bool), prefix_usage: HashMap<String, u64>) -> admin_types::BucketAccessInfo {
        // Fetch the data usage of the current bucket
        let bui = self.app.buckets.bucket_quota_sys.get_bucket_usage_info(&call.ctx, &bucket.name).await;
        admin_types::BucketAccessInfo {
            name: bucket.name.clone(),
            created: bucket.created.clone(),
            size: bui.size,
            objects: bui.objects_count,
            object_sizes_histogram: bui.object_sizes_histogram.clone(),
            object_versions_histogram: bui.object_versions_histogram.clone(),
            prefix_usage: prefix_usage,
            details: Some(self.bucket_details(&call.ctx, &bucket.name).await),
            access: admin_types::AccountAccess { read: access.0, write: access.1, ..Default::default() },
            ..Default::default()
        }
    }

/// The configuration of the bucket that the account information tells of: versioning, replication, locking, quota, tags.
    pub(super) async fn bucket_details(&self, ctx: &Ctx, bucket: &str) -> admin_types::BucketDetails {
        let buckets = &self.app.buckets;
        let lcfg = buckets.bucket_object_lock_sys.get_value(bucket).await.ok();
        let quota = buckets.bucket_quota_sys.get_value(ctx, bucket).await.ok().flatten();
        let rcfg = buckets.bucket_metadata_sys.get_replication_config(ctx, bucket).await.ok();
        let tcfg = buckets.bucket_metadata_sys.get_tagging_config(bucket).await.ok().map(|(config, _)| config);
        admin_types::BucketDetails {
            versioning: buckets.bucket_versioning_sys.enabled(bucket).await,
            versioning_suspended: buckets.bucket_versioning_sys.suspended(bucket).await,
            replication: rcfg.is_some(),
            locking: lcfg.is_some_and(|lock_config| lock_config.lock_enabled),
            quota: quota,
            tagging: tcfg,
            ..Default::default()
        }
    }

// InfoCannedPolicy - GET /api/v1/policies/{name}
    //
    // The reply is the policy JSON; with the query parameter `v=2` it carries the policy timestamps as well.
    pub(crate) async fn info_canned_policy(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::GET_POLICY_ADMIN_ACTION).await?;
        let name = call.var("name");
        if new_mapped_policy(&name).to_slice().len() != 1 {
            return Err(call.fail_err(&anyhow::Error::new(IamError::TooManyPolicies)));
        }
        set_req_info_policy_name(&call.ctx, &name);
        let policy_doc = self.app.iam.iam_sys.info_policy(&name).map_err(|err| call.fail_err(&err))?;
        // Is the new API version being requested?
        match call.form("v").as_str() {
            "2" => call.ok_bytes(policy_indented(&policy_doc)),
            "" => {
                // Return the older API response value of just the policy json.
                // json.RawMessage is re-indented (not marshalled as a byte array)
                let raw_policy: serde_json::Value = serde_json::from_slice(&policy_doc.policy).unwrap_or(serde_json::Value::Null);
                call.ok_bytes(policy_indented(&raw_policy))
            }
            _ => Err(call.fail_err(&anyhow!("invalid version parameter 'v' supplied"))),
        }
    }

// ListBucketPolicies - GET /api/v1/policies?bucket={bucket}
    pub(crate) async fn list_bucket_policies(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_USER_POLICIES_ADMIN_ACTION).await?;
        self.list_policies_reply(&call, &call.form("bucket")).await
    }

// ListCannedPolicies - GET /api/v1/policies
    pub(crate) async fn list_canned_policies(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::LIST_USER_POLICIES_ADMIN_ACTION).await?;
        self.list_policies_reply(&call, "").await
    }

/// The policies (of the bucket, all when empty) as the JSON object `name -> policy` that clients read.
    pub(super) async fn list_policies_reply(&self, call: &AdminCall, bucket: &str) -> AdminResult {
        let policies = self.app.iam.iam_sys.list_policies(&call.ctx, bucket).await.map_err(|err| call.fail_err(&err))?;
        call.ok_bytes(encode_json_line(&policies))
    }
}
