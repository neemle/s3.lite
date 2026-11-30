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
