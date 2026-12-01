use super::*;
use super::tag_demands::TagDemands;
use crate::pkg::policy;
use crate::substitute_condition_variables;
use std::collections::{HashMap, HashSet};
use crate::internal::auth;
use crate::{INHERITED_POLICY_TYPE, SESSION_POLICY_NAME_EXTRACTED, iam_policy_claim_name_sa};

#[test]
fn existing_tag_candidates_satisfy_all_keys_of_a_matching_allow() {
    let definition = policy::Policy::unmarshal_json(br#"{"Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":["audit","ops"],"s3:ExistingObjectTag/scope":"daily"}}},
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::other/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"unrelated"}}}
    ]}"#).unwrap();
    let args = policy::Args {
        action: policy::GET_OBJECT_ACTION, bucket_name: "reports".into(), object_name: "report.csv".into(), ..Default::default()
    };
    let mut demands = TagDemands::default();
    demands.collect_policy_set(&[definition], &args, &HashMap::new());
    let candidates = demands.combined();

    assert_eq!(candidates.len(), 2);
    for team in ["audit", "ops"] {
        let wanted = format!("team={team}");
        assert!(candidates.iter().any(|candidate| {
            let tags: HashSet<_> = candidate.split('&').collect();
            tags == HashSet::from(["scope=daily", wanted.as_str()])
        }));
    }
}

#[test]
fn the_absence_of_a_required_tag_is_a_candidate_for_a_tag_dependent_deny() {
    let definition = policy::Policy::unmarshal_json(br#"{"Statement":[
        {"Effect":"Deny","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"restricted"}}},
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"}
    ]}"#).unwrap();
    let candidates = existing_object_tags_candidates_for(policy::DENY, &definition.statements[0].conditions, &HashMap::new());
    assert!(candidates.iter().any(HashMap::is_empty));
    assert!(candidates.iter().all(|tags| tags.get("classification").map(String::as_str) != Some("restricted")));
    assert!(existing_object_tags_candidates_for(policy::ALLOW, &definition.statements[1].conditions, &HashMap::new()).is_empty());
}

#[test]
fn tag_candidates_are_deduplicated_and_bounded_before_policy_evaluation() {
    let first = HashMap::from([("location".into(), "site-0".into())]);
    let invalid = HashMap::from([("x".repeat(129), "unrepresentable".into())]);
    let mut alternatives = vec![first.clone(), first, invalid];
    alternatives.extend((1..=MAX_EXISTING_TAG_CANDIDATES).map(|index| {
        HashMap::from([("location".to_string(), format!("site-{index}"))])
    }));

    let candidates = combine_existing_object_tags(vec![alternatives]);
    assert_eq!(candidates.len(), MAX_EXISTING_TAG_CANDIDATES);
    assert_eq!(candidates.iter().collect::<HashSet<_>>().len(), candidates.len());
    assert_eq!(candidates[0], "location=site-0");
    assert_eq!(candidates.last().unwrap(), &format!("location=site-{}", MAX_EXISTING_TAG_CANDIDATES - 1));
}

#[test]
fn versioned_object_and_tag_actions_select_their_matching_policy_actions() {
    for (base, versioned) in [
        (policy::GET_OBJECT_ACTION, policy::GET_OBJECT_VERSION_ACTION),
        (policy::GET_OBJECT_TAGGING_ACTION, policy::GET_OBJECT_VERSION_TAGGING_ACTION),
        (policy::PUT_OBJECT_TAGGING_ACTION, policy::PUT_OBJECT_VERSION_TAGGING_ACTION),
        (policy::DELETE_OBJECT_TAGGING_ACTION, policy::DELETE_OBJECT_VERSION_TAGGING_ACTION),
    ] {
        assert_eq!(object_version_action(base, "current-version"), (versioned, true));
        assert_eq!(object_version_action(base, ""), (base, false));
    }
    assert_eq!(object_version_action(policy::LIST_BUCKET_ACTION, "current-version"), (policy::LIST_BUCKET_ACTION, false));
}

#[tokio::test]
async fn a_denied_version_check_restores_the_original_request_identity() {
    use crate::internal::logger::{ReqInfo, request_info, set_req_info};
    use s3lite_ctx::Ctx;
    use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;

    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let request = request_info(&ctx);
    request.set_bucket_name("reports".into());
    request.set_object_name("existing.csv".into());
    request.set_version_id("original-version".into());

    let outcome = with_scoped_req_object(&ctx, "audit", "versioned.csv", "requested-version", || async {
        let current = request_info(&ctx);
        assert_eq!(current.bucket_name.get(), "audit");
        assert_eq!(current.object_name.get(), "versioned.csv");
        assert_eq!(current.version_id.get(), "requested-version");
        ERR_ACCESS_DENIED
    }).await;

    assert_eq!(outcome, ERR_ACCESS_DENIED);
    assert_eq!(request.bucket_name.get(), "reports");
    assert_eq!(request.object_name.get(), "existing.csv");
    assert_eq!(request.version_id.get(), "original-version");
}

#[test]
fn a_bucket_statement_that_matches_the_request_becomes_a_tag_demand() {
    let document: &[u8] = br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject",
         "Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"restricted"}}},
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject",
         "Resource":"arn:aws:s3:::reports/other.csv"}
    ]}"#;
    let bucket_policy = policy::parse_bucket_policy_config(document, "reports").unwrap();
    let args = policy::BucketPolicyArgs {
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "reports".into(),
        object_name: "daily.csv".into(),
        ..Default::default()
    };

    let mut demands = TagDemands::default();
    demands.collect_bucket_policy(&bucket_policy, &args, &HashMap::new());

    assert_eq!(demands.denies.len(), 1, "the matching Deny statement asks for the tags that keep it from firing");
    assert_eq!(demands.allows.len(), 1);
    assert!(demands.allows[0].is_empty(), "the Allow statement for another object asks for nothing");
}

#[test]
fn a_deny_that_asks_for_no_tags_adds_no_demand() {
    let mut demands = TagDemands::default();
    let mut from_set: Vec<HashMap<String, String>> = Vec::new();

    demands.collect(&mut from_set, policy::DENY, &Default::default(), &HashMap::new());

    assert!(demands.denies.is_empty());
    assert!(from_set.is_empty());
}

#[tokio::test]
async fn unread_tag_mappings_answer_a_group_lookup_without_touching_storage() {
    use crate::iam_sys::test_support::app_with_memory_iam;
    use crate::IamMappingLoader;

    use s3lite_ctx::Ctx;

    let (_app, iam) = app_with_memory_iam().await;
    let mappings = UnreadTagMappings { iam_store_sys: iam.store() };
    let mut groups = HashMap::new();

    let error = mappings.load_group(&Ctx::background(), "readers", &mut groups).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &crate::IamError::NoSuchGroup));
    assert!(groups.is_empty());
}

// An Allow statement whose tag test is written so that the operand list is
// supplied by the test: the opening of a document and its closing braces.
const ALLOW_ON_LOCATION: &str = r#"{"Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*","Condition":{"StringEquals":{"s3:ExistingObjectTag/location":"#;
const ALLOW_ON_TWO_TAGS: &str = r#"{"Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*","Condition":{"StringEquals":{"s3:ExistingObjectTag/location":"audit","s3:ExistingObjectTag/"#;
const CLOSE: &str = r#"}}}]}"#;
// The search guesses tag values from the condition operands, so it is bounded:
// the authorization step will not try more than MAX_EXISTING_TAG_CANDIDATES of them.
#[test]
fn the_search_for_existing_tag_values_stops_at_the_candidate_limit() {
    let operands: Vec<String> = (0..MAX_EXISTING_TAG_CANDIDATES).map(|index| format!("site-{index}")).collect();
    let document = String::from(ALLOW_ON_LOCATION) + &serde_json::to_string(&operands).unwrap() + CLOSE;
    let definition = policy::Policy::unmarshal_json(document.as_bytes()).unwrap();

    let candidates = existing_object_tags_candidates_for(policy::ALLOW, &definition.statements[0].conditions, &HashMap::new());

    assert_eq!(candidates.len(), MAX_EXISTING_TAG_CANDIDATES, "the search stops at the limit instead of trying every operand");
    let guessed: HashSet<String> = candidates.iter().map(|tags| tags["location"].clone()).collect();
    assert_eq!(guessed.len(), candidates.len(), "every candidate guesses a different value");
    assert!(candidates.iter().all(|tags| tags.len() == 1), "one candidate carries exactly one tag");
}

#[test]
fn an_allow_on_a_tag_the_store_cannot_hold_asks_for_no_candidates_at_all() {
    let unrepresentable = "x".repeat(129);
    let document = String::from(ALLOW_ON_TWO_TAGS) + &unrepresentable + "\":\"audit\"" + CLOSE;
    let definition = policy::Policy::unmarshal_json(document.as_bytes()).unwrap();

    let candidates = existing_object_tags_candidates_for(policy::ALLOW, &definition.statements[0].conditions, &HashMap::new());

    assert!(candidates.is_empty(), "a key no tag can carry makes the whole statement unsatisfiable, so nothing is guessed");
}

// A policy variable is resolved only when the request really carries a value:
// an empty list or an empty first value must leave the text as written.
#[test]
fn a_policy_variable_is_resolved_only_from_a_non_empty_first_value() {
    let key = &policy::condition::COMMON_KEYS[0];
    let template = format!("prefix-{}", key.var_name());

    let filled = HashMap::from([(key.name().to_string(), vec!["daily".to_string()])]);
    assert_eq!(substitute_condition_variables(&template, &filled), "prefix-daily");

    let no_values = HashMap::from([(key.name().to_string(), Vec::new())]);
    assert_eq!(substitute_condition_variables(&template, &no_values), template.as_str(), "a key with no value at all substitutes nothing");

    let empty_value = HashMap::from([(key.name().to_string(), vec![String::new()])]);
    assert_eq!(substitute_condition_variables(&template, &empty_value), template.as_str(), "an empty first value is not a value to substitute");

    let unrelated = HashMap::from([("s3:ExistingObjectTag/location".to_string(), vec!["daily".to_string()])]);
    assert_eq!(substitute_condition_variables(&template, &unrelated), template.as_str(), "a value under another key never resolves this one");
}
#[test]
fn a_tag_combination_no_object_can_carry_is_never_offered_as_a_candidate() {
    let first: HashMap<String, String> = (0..6).map(|index| (format!("base{index}"), "one".to_owned())).collect();
    let second: HashMap<String, String> = (6..12).map(|index| (format!("base{index}"), "two".to_owned())).collect();

    let candidates = combine_existing_object_tags(vec![vec![first.clone()], vec![second.clone()]]);

    assert_eq!(candidates.len(), 2, "each set alone is a candidate, their twelve-tag union is not");
    let expected = [
        first.iter().map(|(key, value)| format!("{key}={value}")).collect::<HashSet<_>>(),
        second.iter().map(|(key, value)| format!("{key}={value}")).collect::<HashSet<_>>(),
    ];
    let offered: Vec<HashSet<String>> = candidates.iter().map(|candidate| candidate.split('&').map(str::to_owned).collect()).collect();
    assert_eq!(offered, expected, "a candidate never asks for more tags than one object can hold");
}

#[test]
fn a_service_account_that_inherits_the_parent_policy_carries_no_session_policy_of_its_own() {
    let encoded = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"}]}"#;
    let mut inherited = auth::create_credentials("report-service", "unit-service-secret").unwrap();
    inherited.claims.insert(iam_policy_claim_name_sa(), serde_json::json!(INHERITED_POLICY_TYPE));
    inherited.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(encoded));

    assert!(session_policy_of(&inherited, true).is_none(), "the grant of an inheriting account is its parent policy");

    let mut own = auth::create_credentials("report-service", "unit-service-secret").unwrap();
    own.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(encoded));
    assert_eq!(session_policy_of(&own, true).unwrap().statements.len(), 1, "a derived account keeps the session it was issued with");
    assert!(session_policy_of(&own, false).is_none(), "a base account has no session policy to add to its own grants");
}
