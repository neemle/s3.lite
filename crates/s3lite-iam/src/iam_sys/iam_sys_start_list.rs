use crate::*;
use crate::prelude::*;
use crate::internal::{arn, color, logger};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_rt::supervisor::spawn_supervised;
use chrono::Timelike;
use crate::admin_types;
use crate::domain::kernel::pathx;
use std::collections::HashMap;
use std::time::Duration;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::log_peer_failures;
use crate::iam_sys::refresh_schedule::RefreshSchedule;
use crate::iam_sys::watched_record::WatchedRecord;
use crate::iam_sys::constants::WATCHED_RECORDS;

impl IAMSys {
    /// Starts the watcher of the IAM config changes (iamStorageWatcher); supervised, a panic restarts the watch.
    pub fn start_iam_watcher(self: &Arc<Self>, ctx: &Ctx) {
        let watcher = self.store().iam_storage_api.clone().as_watcher();
        let Some(watcher) = watcher else { return };
        let (sys, ctx) = (self.clone(), ctx.clone());
        spawn_supervised("IAM config watcher", ctx.to_token(), move || {
            let (sys, ctx, watcher) = (sys.clone(), ctx.clone(), watcher.clone());
            async move { sys.watch_iam_config(&ctx, watcher).await }
        });
    }

    pub(super) async fn watch_iam_config(&self, ctx: &Ctx, watcher: Arc<dyn IamConfigWatcher>) {
        let mut events = watcher.watch(ctx, IAM_CONFIG_PREFIX);
        while let Some(event) = events.recv().await {
            if let Err(error) = self.load_watched_event(ctx, event).await {
                // we simply log errors
                iam_log_if(ctx, Some(&anyhow!("Failure in loading watch event: {error}")), &[logger::WARNING_KIND]);
            }
        }
    }

    /// Starts the periodic IAM refresh, supervised: a panic restarts the loop.
    pub fn start_iam_refresh(self: &Arc<Self>, ctx: &Ctx, refresh_interval: Duration) {
        let (sys, task_ctx) = (self.clone(), ctx.clone());
        spawn_supervised("IAM periodic refresh", ctx.to_token(), move || {
            let (sys, task_ctx) = (sys.clone(), task_ctx.clone());
            async move { sys.periodic_routines(&task_ctx, refresh_interval).await }
        });
    }

    pub async fn periodic_routines(self: &Arc<Self>, ctx: &Ctx, base_interval: Duration) {
        let mut schedule = RefreshSchedule::new(base_interval);
        let mut timer = Box::pin(tokio::time::sleep(schedule.next_wait()));

        let mut last_purge_hour: i64 = -1;
        loop {
            tokio::select! {
                _ = &mut timer => {}
                _ = ctx.cancelled() => {
                    return;
                }
            }
            let refresh_start_wall = self.refresh_once(ctx).await;

            // Run purge routines once in each hour.
            if refresh_start_wall.hour() as i64 != last_purge_hour {
                last_purge_hour = refresh_start_wall.hour() as i64;
                self.purge_departed_identities(ctx).await;
            }

            timer.as_mut().reset(tokio::time::Instant::now() + schedule.next_wait());
        }
    }

    // Load all IAM items (except STS creds) once; returns when the refresh started.
    pub(super) async fn refresh_once(&self, ctx: &Ctx) -> Timestamp {
        let refresh_start = std::time::Instant::now();
        let refresh_start_wall: Timestamp = Timestamp::now();
        if let Err(error) = self.load(ctx, false).await {
            iam_log_if(ctx, Some(&anyhow!("Failure in periodic refresh for IAM (duration: {:?}): {}", refresh_start.elapsed(), error)), &[logger::WARNING_KIND]);
        }
        refresh_start_wall
    }

    // Poll and remove accounts for those users who were removed from LDAP/OpenID.
    pub(super) async fn purge_departed_identities(&self, ctx: &Ctx) {
        if self.ldap_config.read().enabled() {
            self.purge_expired_credentials_for_ldap(ctx).await;
            self.update_group_memberships_for_ldap(ctx).await;
        }
        if self.open_id_config.read().provider_enabled() {
            self.purge_expired_credentials_for_external_sso(ctx).await;
        }
    }

    // Prints IAM role ARNs.
    pub fn print_iam_roles(&self) {
        if self.roles_map.read().is_empty() {
            return;
        }
        let mut arns: Vec<String> = Vec::new();
        for arn in self.roles_map.read().keys() {
            arns.push(arn.string());
        }
        arns.sort();
        let mut msgs: Vec<String> = Vec::with_capacity(arns.len());
        for arn in arns.iter() {
            msgs.push(color::bold(arn));
        }

        logger::info(&format!("{} {}", color::blue("IAM Roles:"), msgs.join(" ")), &[]);
    }

    // HasWatcher - returns if the IAM system has a watcher to be notified of
    // changes.
    pub fn has_watcher(&self) -> bool {
        self.store().has_watcher()
    }

    pub async fn load_watched_event(&self, ctx: &Ctx, event: IamWatchEvent) -> Result<()> {
        let Some((prefix, record)) = WATCHED_RECORDS.iter().find(|(prefix, _)| event.key_path.starts_with(prefix)) else {
            return Ok(());
        };
        let relative_path = event.key_path.strip_prefix(prefix).unwrap_or(&event.key_path);

        let ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let cancel = ctx.clone();
        let _cancel = scopeguard::guard((), |_| cancel.cancel());

        let store = self.store();
        match record {
            WatchedRecord::User(user_type) => store.user_notification_handler(&ctx, &pathx::dir(relative_path), *user_type).await,
            WatchedRecord::Group => store.group_notification_handler(&ctx, &pathx::dir(relative_path)).await,
            WatchedRecord::Policy => store.policy_notification_handler(&ctx, &pathx::dir(relative_path)).await,
            WatchedRecord::PolicyMapping { user_type, is_group } => {
                let user = relative_path.strip_suffix(".json").unwrap_or(relative_path);
                store.policy_mapping_notification_handler(&ctx, user, *is_group, *user_type).await
            }
        }
    }

    // GetRolePolicy - returns policies associated with a role ARN.
    pub fn get_role_policy(&self, arn_str: &str) -> Result<(arn::ARN, String)> {
        let role_arn = match arn::parse_text(arn_str) {
            Ok(parsed) => parsed,
            Err(error) => return Err(anyhow!("RoleARN parse err: {error}")),
        };
        let role_policy = match self.roles_map.read().get(&role_arn) {
            Some(policy_name) => policy_name.clone(),
            None => return Err(anyhow!("RoleARN {arn_str} is not defined.")),
        };
        Ok((role_arn, role_policy))
    }

    // DeletePolicy - deletes a canned policy from backend. `notifyPeers` is true
    // whenever this is called via the API. It is false when called via a
    // notification from another peer. This is to avoid infinite loops.
    pub async fn delete_policy(&self, ctx: &Ctx, policy_name: &str, notify_peers: bool) -> Result<()> {
        self.initialized_store()?;

        let (_, replicated) = iam_replication_time(ctx);
        if !replicated && notify_peers {
            self.reject_builtin_policy_removal(ctx, policy_name).await?;
        }

        self.store().delete_policy(ctx, policy_name, !notify_peers).await?;

        if !notify_peers || self.has_watcher() {
            return Ok(());
        }

        // Notify all other s3.lite peers to delete policy
        log_peer_failures(ctx, &self.auth.notification_sys().delete_policy(ctx, policy_name).await);

        Ok(())
    }

    // Fails when the policy is one of the built-in ones and still exists.
    pub(super) async fn reject_builtin_policy_removal(&self, ctx: &Ctx, policy_name: &str) -> Result<()> {
        if !policy::DEFAULT_POLICIES.iter().any(|builtin| builtin.name == policy_name) {
            return Ok(());
        }
        let iam_store = self.store();
        let existence = match iam_store.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>() {
            Some(object_store) => check_config(ctx, object_store.obj_api.as_ref().unwrap().as_ref(), &get_policy_doc_path(policy_name)).await,
            None => {
                let mut revision = IamRevision::default();
                iam_store.load_iam_config(ctx, &mut revision, &get_policy_doc_path(policy_name)).await
            }
        };
        match existence {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Err(anyhow!("inbuilt policy `{policy_name}` not allowed to be deleted")),
            other => other,
        }
    }

    // InfoPolicy - returns the policy definition with some metadata.
    pub fn info_policy(&self, policy_name: &str) -> Result<admin_types::PolicyInfo> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        let policy_doc = self.store().get_policy_doc(policy_name)?;

        let policy_json = serde_json::to_vec(&policy_doc.policy)?;

        Ok(admin_types::PolicyInfo {
            policy_name: policy_name.to_string(),
            policy: policy_json,
            create_date: policy_doc.create_date,
            update_date: policy_doc.update_date,
        })
    }

    // ListPolicies - lists all canned policies.
    pub async fn list_policies(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        self.store().list_policies(ctx, bucket_name).await
    }

    // ListPolicyDocs - lists all canned policy docs.
    pub async fn list_policy_docs(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        self.store().list_policy_docs(ctx, bucket_name).await
    }

    // SetPolicy - sets a new named policy.
    pub async fn set_policy(&self, ctx: &Ctx, policy_name: &str, new_policy: policy::Policy) -> Result<Timestamp> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        let updated_at = self.store().set_policy(ctx, policy_name, new_policy).await?;

        if !self.has_watcher() {
            // Notify all other s3.lite peers to reload policy
            log_peer_failures(ctx, &self.auth.notification_sys().load_policy(ctx, policy_name).await);
        }
        Ok(updated_at)
    }

    // RevokeTokens - revokes all STS tokens, or those of specified type, for a user
    // If `tokenRevokeType` is empty, all tokens are revoked.
    pub async fn revoke_tokens(&self, ctx: &Ctx, access_key: &str, token_revoke_type: &str) -> Result<()> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }

        // TODO(compile): store.RevokeTokens returns Result<Vec<String>>, so the committed keys of a partially failed revocation are not available.
        let (keys, error) = match self.store().revoke_tokens(ctx, access_key, token_revoke_type).await {
            Ok(keys) => (keys, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        // Publish every committed tombstone even if another token failed to save.
        for key in keys.iter() {
            self.notify_for_user(ctx, key, true).await;
            // Offline peers recover this same record through IAM deletion healing.
            let hook_result = self.auth.site_replication_sys().iam_change_hook(admin_types::SRIAMItem { type_: IAM_STS_DELETE_TYPE.to_string(), name: key.to_string(), ..Default::default() }).await;
            iam_log_if(ctx, hook_result.err().as_ref(), &[]);
        }
        error.map_or(Ok(()), Err)
    }
}
