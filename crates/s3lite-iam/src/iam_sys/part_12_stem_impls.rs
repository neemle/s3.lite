//! `impl IAMSys` blocks that sat inside request-authentication and batch-authorization stems of the Go port (auth-handler-unread-tags, batch-authz); the type and its impl blocks live in one crate now.
#![warn(unused_must_use)]
use crate::auth_handler_unread_tags::{UnreadTagMappings, session_policy_of};
use crate::iam_sys::part_01_users_sys_type::IAMSys;
use crate::iam_sys::part_10_impl_iam_sys::IamStoreSlots;
use s3lite_batch::batch_principal::{BATCH_SUBMITTER_ROOT, BatchJobPrincipal, batch_session_policy};
use s3lite_iam_store::auth_ports::AuthPorts;
use s3lite_iam_store::batch_policy_reads::batch_policies_named;
use s3lite_iam_store::batch_policy_snapshot::BatchPolicySnapshot;
use s3lite_ports::hubs::iam::{CredentialLookup, IamLifecycle, PolicyAssignment, PolicyEntityQueries};
use s3lite_service_core::cmd::{BucketMetadataRegistry, iam_policy_claim_name_sa};
use s3lite_service_core::cmd::iam_support::INHERITED_POLICY_TYPE;
use s3lite_types::domain::types::typed_errors::{IamError, PeerError};
use s3lite_types::reloc::iam::{UserIdentity, new_mapped_policy, snapshot};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::prelude::Result;
use crate::internal::arn;
use crate::internal::auth;
use crate::pkg::policy;

impl IAMSys {
    // The names of the policies that apply to the credential; none when they cannot be determined.
    async fn explicit_deny_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        let name = if derived { &cred.parent_user } else { &cred.access_key };
        let store = self.store();
        let cache = store.rlock();
        let role_arn = (policy::Args { claims: cred.claims.clone(), ..Default::default() }).get_role_arn();
        if *name == self.auth.active_cred().read().access_key {
            return Some(Vec::new());
        }
        if derived && !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn).ok()?;
            return Some(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let no_such_policy = IamError::NoSuchPolicy.to_string();
        let mut names = match cache.policy_db_get(&*store, name, false, false).await {
            Ok((names, _)) => names,
            Err(error) if error.to_string() == no_such_policy => Vec::new(),
            Err(_) => return None,
        };
        let groups = match cache.policy_db_get_groups(&*store, !names.is_empty(), &cred.groups).await {
            Ok(groups) => groups,
            Err(error) if error.to_string() == no_such_policy => Vec::new(),
            Err(_) => return None,
        };
        names.extend(groups);
        if derived && names.is_empty() {
            let (claims, _) = policy::get_policies_from_claims(&cred.claims, &self.iam_policy_claim_name_open_id());
            names = claims.to_slice();
        }
        Some(names)
    }

    pub async fn policy_sets_for_explicit_deny(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.explicit_deny_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        if !names.is_empty()
            && let Ok((available, merged)) = self.store().merge_all_policies(&names.join(",")).await
                && !available.is_empty() {
                    sets[0].push(merged);
                }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
    }
}

impl IAMSys {
    // The names of the policies of the credential in the cache; none when the cache cannot say.
    async fn unread_tag_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        let name = if derived { &cred.parent_user } else { &cred.access_key };
        let store = self.store();
        let cache = store.rlock();
        let role_arn = (policy::Args { claims: cred.claims.clone(), ..Default::default() }).get_role_arn();
        if *name == self.auth.active_cred().read().access_key {
            return Some(Vec::new());
        }
        if derived && !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn).ok()?;
            return Some(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let loader = UnreadTagMappings { iam_store_sys: store.clone() };
        let (mut names, _) = cache.policy_db_get(&loader, name, false, false).await.ok()?;
        let groups = cache.policy_db_get_groups(&loader, !names.is_empty(), &cred.groups).await.ok()?;
        names.extend(groups);
        if derived && names.is_empty() {
            let (claims, _) = policy::get_policies_from_claims(&cred.claims, &self.iam_policy_claim_name_open_id());
            names = claims.to_slice();
        }
        Some(names)
    }

    // unreadTagPolicySets selects only this credential's cached policies. Base
    // and session policies remain separate because both must allow the request.
    // This only supplies candidates, so identity, claims and policy validity are
    // left to the normal authorization on each candidate.
    pub async fn unread_tag_policy_sets(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.unread_tag_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        let store = self.store();
        let cache = store.rlock();
        for name in names.iter() {
            if let Some(doc) = cache.iam_policy_docs_map.get(name) {
                sets[0].push(doc.policy.clone());
            }
        }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
    }
}

impl IAMSys {
    // identityRecord returns the stored identity of a non-root access key.
    pub fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (identity, ok) = self.store().get_user(access_key);
        Ok((identity, ok))
    }
}

impl IAMSys {
    // The names of the policies that are mapped to the principal.
    async fn batch_mapped_policy_names(&self, principal: &BatchJobPrincipal, args: &policy::Args, snapshot: &BatchPolicySnapshot) -> Result<Vec<String>> {
        let derived = principal.temp || principal.service;
        let owner_derived = derived && principal.parent_user == self.auth.active_cred().read().access_key;
        if principal.typ == BATCH_SUBMITTER_ROOT || owner_derived {
            return Ok(Vec::new());
        }
        if !derived {
            let own = snapshot.mapped_policies(&principal.access_key, &args.groups).await?;
            return Ok(own.into_iter().collect());
        }
        let role_arn = args.get_role_arn();
        if !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn)?;
            return Ok(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let mut names: Vec<String> = snapshot.mapped_policies(&principal.parent_user, &args.groups).await?.iter().cloned().collect();
        // The claimed policies apply only when nothing is mapped.
        if names.is_empty() {
            let (claimed, found) = policy::get_policies_from_claims(&args.claims, &self.iam_policy_claim_name_open_id());
            if found {
                names.extend(claimed.to_slice());
            }
        }
        Ok(names)
    }

    // batchLocalPolicies returns every local policy that can take part in the
    // decision on args: mapped, the mapped policies merged as IsAllowed would
    // merge them, when withMapped is set (no authorization plugin), and session,
    // the session policy. Each is nil when it takes no part.
    pub async fn batch_local_policies(&self, principal: &BatchJobPrincipal, args: &policy::Args, with_mapped: bool, snapshot: Option<&BatchPolicySnapshot>) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        if with_mapped && args.is_owner {
            // IsAllowed does not evaluate any policy for the owner.
            return Ok((None, None));
        }
        let mut mapped: Option<policy::Policy> = None;
        if with_mapped {
            // The caller holds the snapshot through evaluation. LazyLock mapping loads and
            // selected documents therefore belong to one cache revision.
            let snapshot = snapshot.unwrap();
            let names = self.batch_mapped_policy_names(principal, args, snapshot).await?;
            mapped = Some(policy::merge_all_policies(&batch_policies_named(snapshot, &names).await?));
        }
        let inherits_parent_policy = principal.service && principal.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()) == Some(INHERITED_POLICY_TYPE);
        if (principal.temp || principal.service) && !inherits_parent_policy {
            return Ok((mapped, batch_session_policy(principal)?));
        }
        Ok((mapped, None))
    }
}
