use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use crate::ports::iam::MappedPolicyKey;
use crate::s3_client::pkg::set;
use crate::admin_types;
use crate::internal::{auth, jwt};
use crate::internal::config::identity::openid;
use crate::iam_store::iam_format_policy_cache::{claim_value, decoded_name, passes, sorted_policies};
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::parent_user_info::ParentUserInfo;
use crate::iam_store::name_predicate::NamePredicate;
use crate::iam_store::name_decoder::NameDecoder;

#[cfg(test)]
#[path = "parent_revalidation_tests.rs"]
mod parent_revalidation_tests;

impl IAMStoreSys {
    // GetAllParentUsers - returns all distinct "parent-users" associated with STS
    // or service credentials, mapped to all distinct roleARNs associated with the
    // parent user. The dummy role ARN is associated with parent users from
    // policy-claim based OpenID providers. The root credential as a parent
    // user is not included in the result.
    pub fn get_all_parent_users(&self) -> HashMap<String, ParentUserInfo> {
        let cache = self.rlock();

        self.get_parent_users(&cache)
    }

    // assumes store is locked by caller.
    pub fn get_parent_users(&self, cache: &IamCache) -> HashMap<String, ParentUserInfo> {
        let mut parents = self.parents_of(&cache.iam_users_map);
        for (parent, info) in self.parents_of(&cache.iam_sts_accounts_map) {
            // Keep the subject and roles already selected from the service-account table.
            parents.entry(parent).or_insert(info);
        }
        parents
    }

    fn parents_of(&self, identities: &HashMap<String, UserIdentity>) -> HashMap<String, ParentUserInfo> {
        let mut parents: HashMap<String, ParentUserInfo> = HashMap::new();
        for identity in identities.values() {
            let credentials = &identity.credentials;
            // Only consider service account or STS credentials with
            // non-empty session tokens.
            let derives_from_parent = credentials.is_service_account() || credentials.is_temp();
            if !derives_from_parent || credentials.session_token.is_empty() {
                continue;
            }
            let Some(claims) = self.session_token_claims(credentials) else {
                continue;
            };
            let parent = &credentials.parent_user;
            if parent.is_empty() || *parent == self.auth.active_cred().read().access_key {
                continue;
            }

            let sub_claim_value = claim_value(&claims, LDAP_ACTUAL_USER)
                .or_else(|| claim_value(&claims, SUB_CLAIM))
                .unwrap_or_else(|| parent.clone());
            let role_arn = claim_value(&claims, ROLE_ARN_CLAIM).unwrap_or_else(|| openid::DUMMY_ROLE_ARN.string());
            let role_arns = match parents.get(parent).cloned() {
                Some(existing) => existing.role_arns.union(set::create_string_set(vec![role_arn])),
                None => set::create_string_set(vec![role_arn]),
            };
            parents.insert(parent.clone(), ParentUserInfo { sub_claim_value, role_arns });
        }

        parents
    }

    // The claims of the session token of a service account or temporary credential; None when the token cannot be read.
    pub(super) fn session_token_claims(&self, credentials: &auth::Credentials) -> Option<jwt::MapClaims> {
        let secret_key = if credentials.is_service_account() { Some(credentials.secret_key.clone()) } else { get_token_signing_key(&self.auth).ok() };
        secret_key.and_then(|secret_key| get_claims_from_token_with_secret_with(&self.auth, &credentials.session_token, &secret_key).ok())
    }

    // GetAllSTSUserMappings - Loads all STS user policy mappings from storage and
    // returns them. Also gets any STS users that do not have policy mappings but have
    // Service Accounts or STS keys (This is useful if the user is part of a group)
    pub async fn get_all_sts_user_mappings(&self, user_predicate: NamePredicate<'_>) -> Result<HashMap<String, String>> {
        let cache = self.rlock();

        let mut sts_map: HashMap<String, String> = HashMap::new();
        let loaded = MappedPolicyMap::new();
        self.load_mapped_policies(&Ctx::background(), STS_USER, false, &loaded).await?;

        for (user, mapped_policy) in snapshot(&loaded) {
            if passes(user_predicate, &user) {
                sts_map.insert(user, mapped_policy.policies);
            }
        }

        for user in self.get_parent_users(&cache).into_keys() {
            if !sts_map.contains_key(&user) && passes(user_predicate, &user) {
                sts_map.insert(user, String::new());
            }
        }
        Ok(sts_map)
    }

    // Assumes store is locked by caller. If userMap is empty, returns all user mappings.
    pub async fn list_user_policy_mappings(&self, cache: &IamCache, user_map: &HashMap<String, set::StringSet>,
        user_predicate: NamePredicate<'_>, decode_func: NameDecoder<'_>,
    ) -> Vec<admin_types::UserPolicyEntities> {
        let sts_map = MappedPolicyMap::new();
        let mut entities_by_user = self.requested_user_entities(cache, user_map, decode_func, &sts_map).await;

        Self::add_local_user_policies(cache, user_map, user_predicate, decode_func, &mut entities_by_user);

        for (user, mapped_policy) in snapshot(&sts_map).into_iter().filter(|(user, _)| passes(user_predicate, user)) {
            let mut entities = entities_by_user.get(&user).cloned().unwrap_or_default();
            entities.policies = Some(sorted_policies(&mapped_policy));
            entities_by_user.insert(user, entities);
        }

        let mut result: Vec<admin_types::UserPolicyEntities> = entities_by_user
            .into_values()
            .filter(|entities| entities.policies.is_some() || entities.member_of_mappings.is_some())
            .collect();

        result.sort_by(|left, right| left.user.cmp(&right.user));

        result
    }

    // The entities of the users the caller asked for, with the mappings of the groups they belong to; the parent user
    // mappings found on the way go into `sts_map`.
    pub(super) async fn requested_user_entities(&self, cache: &IamCache, user_map: &HashMap<String, set::StringSet>, decode_func: NameDecoder<'_>, sts_map: &MappedPolicyMap) -> HashMap<String, admin_types::UserPolicyEntities> {
        let mut entities_by_user: HashMap<String, admin_types::UserPolicyEntities> = HashMap::with_capacity(user_map.len());
        for (user, group_set) in user_map {
            // Attempt to load parent user mapping for STS accounts
            let _ = self.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name: user, user_type: STS_USER, is_group: false }, sts_map).await;
            let mut entities = admin_types::UserPolicyEntities { user: decoded_name(decode_func, user), ..Default::default() };
            if !group_set.is_blank() {
                entities.member_of_mappings = Some(self.list_group_policy_mappings(cache, group_set.clone(), None, decode_func));
            }
            entities_by_user.insert(user.clone(), entities);
        }
        entities_by_user
    }

    // Adds the policies of the local user mappings to the entities (all users when none were asked for).
    pub(super) fn add_local_user_policies(cache: &IamCache, user_map: &HashMap<String, set::StringSet>, user_predicate: NamePredicate<'_>, decode_func: NameDecoder<'_>, entities_by_user: &mut HashMap<String, admin_types::UserPolicyEntities>) {
        for (user, mapped_policy) in snapshot(&cache.iam_user_policy_map) {
            if !passes(user_predicate, &user) {
                continue;
            }

            let mut entities = match entities_by_user.get(&user) {
                Some(existing) => existing.clone(),
                None if !user_map.is_empty() => continue,
                None => admin_types::UserPolicyEntities { user: decoded_name(decode_func, &user), ..Default::default() },
            };

            entities.policies = Some(sorted_policies(&mapped_policy));
            entities_by_user.insert(user, entities);
        }
    }

    // Assumes store is locked by caller. If groups is empty, returns all group mappings.
    pub fn list_group_policy_mappings(&self, cache: &IamCache, groups_set: set::StringSet,
        group_predicate: NamePredicate<'_>, decode_func: NameDecoder<'_>,
    ) -> Vec<admin_types::GroupPolicyEntities> {
        let mut result: Vec<admin_types::GroupPolicyEntities> = Vec::new();

        for (group, mapped_policy) in snapshot(&cache.iam_group_policy_map) {
            if !passes(group_predicate, &group) {
                continue;
            }

            if !groups_set.is_blank() && !groups_set.includes(&group) {
                continue;
            }

            result.push(admin_types::GroupPolicyEntities {
                group: decoded_name(decode_func, &group),
                policies: sorted_policies(&mapped_policy),
                ..Default::default()
            });
        }

        result.sort_by(|left, right| left.group.cmp(&right.group));

        result
    }
}
