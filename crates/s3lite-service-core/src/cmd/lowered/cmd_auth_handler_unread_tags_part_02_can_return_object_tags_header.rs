//! Items lowered out of `cmd/auth_handler_unread_tags/part_02_can_return_object_tags_header` so that the crates form a DAG (services split, phase A).

use anyhow::Result;
use crate::cmd::IAMStoreSys;
use crate::cmd::session_policy_of;
use s3lite_ports::cmd::IamMappingLoader;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::GroupInfo;
use s3lite_types::reloc::iam::MappedPolicyMap;
use s3lite_types::reloc::iam::UsersSysType;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::arn;
use s3lite_types::reloc::iam::new_mapped_policy;
use crate::cmd::IAMSys;
use crate::cmd::AuthCtx;
use crate::cmd::ReqHead;
use crate::cmd::existing_object_tag_values;
use crate::cmd::get_condition_values;
use std::collections::HashMap;
use s3lite_s3client::pkg::set;
use s3lite_s3client::pkg::tags;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_policy::domain::policy::condition;
use s3lite_ctx::Ctx;

// maxExistingTagCandidates bounds the tag sets tried for one request; each
// one costs an authorization.
pub const MAX_EXISTING_TAG_CANDIDATES: usize = 64;

// The tag sets that the statements of the policies ask for, collected while the policies are walked.
#[derive(Default)]
pub struct TagDemands {
    pub allows: Vec<Vec<HashMap<String, String>>>, // per policy set, the tags its Allow statements ask for
    pub denies: Vec<Vec<HashMap<String, String>>>, // per Deny statement, alternative tags that keep it from matching
}

impl TagDemands {
    // Collects the tags of a statement that applies to action on the object, whatever its conditions.
    pub fn collect(&mut self, from_set: &mut Vec<HashMap<String, String>>, effect: policy::Effect, conditions: &condition::Functions, values: &HashMap<String, Vec<String>>) {
        let candidates = existing_object_tags_candidates_for(effect, conditions, values);
        if effect == policy::ALLOW {
            from_set.extend(candidates);
        } else if !candidates.is_empty() {
            self.denies.push(candidates);
        }
    }

    // The statements of the bucket policy that apply to the request become one policy set.
    pub fn collect_bucket_policy(&mut self, bucket_policy: &policy::BucketPolicy, args: &policy::BucketPolicyArgs, values: &HashMap<String, Vec<String>>) {
        let mut from_set: Vec<HashMap<String, String>> = Vec::new();
        for statement in bucket_policy.statements.iter() {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.conditions = Default::default();
            if probe.is_allowed(args) {
                self.collect(&mut from_set, statement.effect, &statement.conditions, values);
            }
        }
        self.allows.push(from_set);
    }

    // The statements of the policies that apply to the request become one policy set.
    pub fn collect_policy_set(&mut self, policies: &[policy::Policy], args: &policy::Args, values: &HashMap<String, Vec<String>>) {
        let mut from_set: Vec<HashMap<String, String>> = Vec::new();
        for statement in policies.iter().flat_map(|policy| policy.statements.iter()) {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.conditions = Default::default();
            if probe.is_allowed(args) {
                self.collect(&mut from_set, statement.effect, &statement.conditions, values);
            }
        }
        self.allows.push(from_set);
    }

    pub fn combined(mut self) -> Vec<String> {
        self.allows.extend(self.denies);
        combine_existing_object_tags(self.allows)
    }
}

// policyExistingObjectTags returns tag sets under which the policies that
// authorize the request may let action through on its object: the bucket
// policy for an anonymous request, else the cached IAM policies and, as a
// second policy set, the session policy of the credential. A tag set passes
// the s3:ExistingObjectTag tests of one Allow statement of each policy set and,
// as far as the same tags allow, keeps the Deny statements that test tags from
// matching. The tag sets are only candidates; the regular authorization
// decides what they allow.
pub async fn policy_existing_object_tags_with(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action) -> Vec<String> {
    let req_info = logger::request_info(ctx);
    let (bucket, object) = (req_info.bucket_name.get(), req_info.object_name.get());
    let mut demands = TagDemands::default();
    if req_info.cred.read().access_key.is_empty() {
        let Ok(bucket_policy) = auth.buckets.policy_sys.get_value(&bucket).await else {
            return Vec::new();
        };
        let values = get_condition_values(auth.iam, request_head, &req_info.region.get(), &auth::anonymous_credentials());
        let args = policy::BucketPolicyArgs { action, bucket_name: bucket, object_name: object, condition_values: values.clone(), ..Default::default() };
        demands.collect_bucket_policy(&bucket_policy, &args, &values);
    } else if auth.iam.authz_plugin().is_none() && auth.iam.iam_sys.initialized() {
        let values = get_condition_values(auth.iam, request_head, "", &req_info.cred.get());
        let args = policy::Args { action, bucket_name: bucket, object_name: object, condition_values: values.clone(), ..Default::default() };
        for policies in auth.iam.iam_sys.unread_tag_policy_sets(&req_info.cred.get()).await.iter() {
            demands.collect_policy_set(policies, &args, &values);
        }
    }
    demands.combined()
}

// The tags of `combo` plus the tags of `addition` that it lacks (first values win conflicts).
pub fn merge_missing_tags(combo: &HashMap<String, String>, addition: Option<&HashMap<String, String>>) -> HashMap<String, String> {
    let mut merged = combo.clone();
    for (key, value) in addition.into_iter().flatten() {
        merged.entry(key.clone()).or_insert_with(|| value.clone());
    }
    merged
}

// The combinations of the tags so far with each alternative of the set, or with none of them (a set may contribute no tags),
// without duplicates and at most MAX_EXISTING_TAG_CANDIDATES of them.
pub fn extend_tag_combinations(combos: &[HashMap<String, String>], from_set: Vec<HashMap<String, String>>) -> Vec<HashMap<String, String>> {
    let additions: Vec<Option<HashMap<String, String>>> = unique_existing_object_tag_maps(from_set).into_iter().map(Some).chain(std::iter::once(None)).collect();
    let mut next: Vec<HashMap<String, String>> = Vec::new();
    let mut seen = set::new_string_set();
    'combinations: for combo in combos {
        for addition in additions.iter() {
            let merged = merge_missing_tags(combo, addition.as_ref());
            let Ok(object_tags) = tags::map_to_object_tags(&merged) else {
                continue;
            };
            if seen.includes(&object_tags.string()) {
                continue;
            }
            seen.add_entry(object_tags.string());
            next.push(merged);
            if next.len() == MAX_EXISTING_TAG_CANDIDATES {
                break 'combinations;
            }
        }
    }
    next
}

// combineExistingObjectTags combines alternatives from each base/session
// Allow set and each tag-dependent Deny. A set may also contribute no tags:
// another statement or another set may already supply what it needs. First
// values win conflicts; the normal authorization decides whether they work.
pub fn combine_existing_object_tags(sets: Vec<Vec<HashMap<String, String>>>) -> Vec<String> {
    let mut combos: Vec<HashMap<String, String>> = vec![HashMap::new()];
    for from_set in sets {
        combos = extend_tag_combinations(&combos, from_set);
    }
    combos.iter()
        .filter(|combo| !combo.is_empty()) // empty tags were already authorized
        .map(|combo| tags::map_to_object_tags(combo).unwrap().string())
        .collect()
}

// Each function tests one key, so the tests of one tag pass or fail whatever the other tags are.
pub fn existing_object_tag_tests_by_key(conditions: &condition::Functions) -> HashMap<String, condition::Functions> {
    let mut by_key: HashMap<String, condition::Functions> = HashMap::new();
    for function in conditions.iter() {
        for key in condition::new_functions(function.clone()).key_list().iter() {
            if key.is(condition::EXISTING_OBJECT_TAG) {
                by_key.entry(key.name()).or_default().push(function.clone());
            }
        }
    }
    by_key
}

// The candidates for the tag of `key`; `values` is a copy, existingObjectTagValues mutates it.
pub fn tag_candidates_for_key(key: &str, tests: &condition::Functions, values: &HashMap<String, Vec<String>>, want: bool) -> Vec<HashMap<String, String>> {
    let tag_key = key.trim_start_matches(&(condition::EXISTING_OBJECT_TAG.name() + "/"));
    existing_object_tag_values(key, tag_key, tests, &mut values.clone(), want)
}

// existingObjectTagsCandidatesFor returns tag sets under which the
// s3:ExistingObjectTag tests of conditions all pass, for an Allow statement,
// or one of them fails, for a Deny statement; a tag left out is absent. For an
// Allow, values for different tag keys are combined, while a Deny needs only
// one failing key. It tries the values named in the conditions, with policy
// variables resolved, wildcard fillers, and absence, then lets the policy
// engine decide whether each candidate really satisfies the conditions.
pub fn existing_object_tags_candidates_for(effect: policy::Effect, conditions: &condition::Functions, values: &HashMap<String, Vec<String>>) -> Vec<HashMap<String, String>> {
    let by_key = existing_object_tag_tests_by_key(conditions);
    if by_key.is_empty() {
        return Vec::new();
    }

    let mut keys: Vec<&String> = by_key.keys().collect();
    keys.sort();
    if effect == policy::DENY {
        let candidates = keys.into_iter().flat_map(|key| tag_candidates_for_key(key, &by_key[key], values, false)).collect();
        return unique_existing_object_tag_maps(candidates);
    }

    let mut candidates: Vec<HashMap<String, String>> = vec![HashMap::new()];
    for key in keys {
        let key_candidates = tag_candidates_for_key(key, &by_key[key], values, true);
        if key_candidates.is_empty() {
            return Vec::new();
        }
        candidates = cross_tag_candidates(&candidates, &key_candidates);
    }
    unique_existing_object_tag_maps(candidates)
}

// Every base with every candidate of the next key merged in (its values win), at most MAX_EXISTING_TAG_CANDIDATES of them.
pub fn cross_tag_candidates(bases: &[HashMap<String, String>], key_candidates: &[HashMap<String, String>]) -> Vec<HashMap<String, String>> {
    bases.iter()
        .flat_map(|base| {
            key_candidates.iter().map(move |key_candidate| {
                let mut merged = base.clone();
                merged.extend(key_candidate.iter().map(|(key, value)| (key.clone(), value.clone())));
                merged
            })
        })
        .take(MAX_EXISTING_TAG_CANDIDATES)
        .collect()
}

pub fn unique_existing_object_tag_maps(candidates: Vec<HashMap<String, String>>) -> Vec<HashMap<String, String>> {
    let mut seen = set::new_string_set();
    let mut unique: Vec<HashMap<String, String>> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let Ok(object_tags) = tags::map_to_object_tags(&candidate) else {
            continue;
        };
        if seen.includes(&object_tags.string()) {
            continue;
        }
        seen.add_entry(object_tags.string());
        unique.push(candidate);
    }
    unique
}

impl IAMSys {
    // The names of the policies of the credential in the cache; none when the cache cannot say.
    pub async fn unread_tag_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        let name = if derived { &cred.parent_user } else { &cred.access_key };
        let store = self.store();
        let cache = store.rlock();
        let role_arn = (policy::Args { claims: cred.claims.clone(), ..Default::default() }).get_role_arn();
        if *name == self.auth.iam.active_cred.read().access_key {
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

// unreadTagMappings reuses the normal user/group mapping lookup without lazy
// storage reads. Missing cache entries contribute no candidates; the regular
// authorization still decides whether any candidate is allowed.
pub struct UnreadTagMappings {
    pub iam_store_sys: Arc<IAMStoreSys>,
}

impl std::ops::Deref for UnreadTagMappings {
    type Target = IAMStoreSys;
    fn deref(&self) -> &IAMStoreSys {
        &self.iam_store_sys
    }
}

#[async_trait::async_trait]
impl IamMappingLoader for UnreadTagMappings {
    fn get_users_sys_type(&self) -> UsersSysType {
        self.iam_store_sys.iam_storage_api.get_users_sys_type()
    }

    async fn load_mapped_policy(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _mapping: &MappedPolicyMap) -> Result<()> {
        Err(IamError::NoSuchPolicy.into())
    }

    async fn load_group(&self, _ctx: &Ctx, _name: &str, _m: &mut HashMap<String, GroupInfo>) -> Result<()> {
        Err(IamError::NoSuchGroup.into())
    }
}
