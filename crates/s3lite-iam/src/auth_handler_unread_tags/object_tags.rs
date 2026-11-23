use crate::*;
use crate::prelude::*;
use std::collections::HashMap;
use crate::internal::{auth, logger};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::{set, tags};
use crate::pkg::policy::condition;
use crate::auth_handler_unread_tags::authorize_versioned::{authorize_versioned_request_with_existing_tags, is_action_explicitly_denied_with, object_version_action};
use crate::auth_handler_unread_tags::constants::MAX_EXISTING_TAG_CANDIDATES;
use crate::auth_handler_unread_tags::tag_demands::TagDemands;

pub async fn can_return_object_tags_header(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, version_id: &str, existing_tags: &str) -> bool {
    let req_info = logger::request_info(ctx);
    let prev_vid = req_info.version_id.get();
    req_info.set_version_id(version_id.to_string());
    scopeguard::defer! { req_info.set_version_id(prev_vid); }

    if is_action_explicitly_denied_with(auth, ctx, request_head, policy::GET_OBJECT_TAGGING_ACTION, TagCtx { existing: existing_tags, request: None }).await {
        return false;
    }
    let (ver_action, ok) = object_version_action(policy::GET_OBJECT_TAGGING_ACTION, version_id);
    if ok
        && is_action_explicitly_denied_with(auth, ctx, request_head, ver_action, TagCtx { existing: existing_tags, request: None }).await {
            return false;
        }
    if authorize_versioned_request_with_existing_tags(auth, ctx, request_head, (policy::GET_OBJECT_TAGGING_ACTION, version_id), existing_tags).await == ERR_NONE {
        return true;
    }
    !req_info.cred.read().access_key.is_empty() &&
        crate::cmd::signed_header_names(request_head).is_some() &&
        authorize_request_with_existing_tags_with(auth, ctx, request_head, policy::REPLICATE_TAGS_ACTION, existing_tags).await == ERR_NONE
}

// authorizeRequestWithUnreadTags decides whether to disclose readErr for an
// object whose stored tags could not be read. It must not grant object access.
//
// Without the tags, an Allow statement that tests s3:ExistingObjectTag cannot
// match, so a caller allowed only by such a statement would get AccessDenied,
// which clients do not retry, for a transient server error such as lost read
// quorum. For a server error, try a bounded set of tags from the caller's
// policies and return the storage error if normal authorization accepts one.
// If no candidate passes, keep AccessDenied. This is not an exhaustive policy
// solver. For any other error, NoSuchKey among them, the tags stay empty.
pub async fn authorize_request_with_unread_tags(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, read_err: impl std::borrow::Borrow<Error>) -> APIErrorCode {
    
    let s3_err = authorize_request_with(auth, ctx, request_head, action).await;
    if s3_err == ERR_NONE || to_api_error(ctx, read_err).http_status_code < http_status(::http::StatusCode::INTERNAL_SERVER_ERROR) {
        return s3_err;
    }
    authorize_request_with_tag_candidates(auth, ctx, request_head, action, s3_err).await
}

pub async fn authorize_request_with_tag_candidates(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action, s3_err: APIErrorCode) -> APIErrorCode {
    for existing_tags in policy_existing_object_tags_with(auth, ctx, request_head, action).await.iter() {
        if authorize_request_with_existing_tags_with(auth, ctx, request_head, action, existing_tags).await == ERR_NONE {
            return ERR_NONE;
        }
    }
    s3_err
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
        let Ok(bucket_policy) = auth.policy_sys().get_value(&bucket).await else {
            return Vec::new();
        };
        let values = get_condition_values(auth.iam, request_head, &req_info.region.get(), &auth::anonymous_credentials());
        let args = policy::BucketPolicyArgs { action, bucket_name: bucket, object_name: object, condition_values: values.clone(), ..Default::default() };
        demands.collect_bucket_policy(&bucket_policy, &args, &values);
    } else if auth.authz_plugin().is_none() && auth.iam_sys().initialized() {
        let values = get_condition_values(auth.iam, request_head, "", &req_info.cred.get());
        let args = policy::Args { action, bucket_name: bucket, object_name: object, condition_values: values.clone(), ..Default::default() };
        for policies in auth.iam_sys().unread_tag_policy_sets(&req_info.cred.get()).await.iter() {
            demands.collect_policy_set(policies, &args, &values);
        }
    }
    demands.combined()
}

// The tags of `combo` plus the tags of `addition` that it lacks (first values win conflicts).
fn merge_missing_tags(combo: &HashMap<String, String>, addition: Option<&HashMap<String, String>>) -> HashMap<String, String> {
    let mut merged = combo.clone();
    for (key, value) in addition.into_iter().flatten() {
        merged.entry(key.clone()).or_insert_with(|| value.clone());
    }
    merged
}

// The combinations of the tags so far with each alternative of the set, or with none of them (a set may contribute no tags),
// without duplicates and at most MAX_EXISTING_TAG_CANDIDATES of them.
fn extend_tag_combinations(combos: &[HashMap<String, String>], from_set: Vec<HashMap<String, String>>) -> Vec<HashMap<String, String>> {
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
fn existing_object_tag_tests_by_key(conditions: &condition::Functions) -> HashMap<String, condition::Functions> {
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
fn tag_candidates_for_key(key: &str, tests: &condition::Functions, values: &HashMap<String, Vec<String>>, want: bool) -> Vec<HashMap<String, String>> {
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
fn cross_tag_candidates(bases: &[HashMap<String, String>], key_candidates: &[HashMap<String, String>]) -> Vec<HashMap<String, String>> {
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
