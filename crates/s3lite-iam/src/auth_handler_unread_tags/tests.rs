use super::*;
use super::tag_demands::TagDemands;
use crate::pkg::policy;
use std::collections::{HashMap, HashSet};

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
