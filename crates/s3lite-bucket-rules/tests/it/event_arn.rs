//! Notification ARNs and target IDs.
use super::common::tid;
use s3lite_bucket_rules::internal::event::{
    ARN, TargetID, arn, is_event_error, new_target_id_set, parse_arn, parse_target_id,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

#[test]
fn an_arn_prints_as_the_sqs_resource_name() {
    let arn = tid("1", "webhook").to_arn("us-east-1");
    assert_eq!(arn.string(), "arn:minio:sqs:us-east-1:1:webhook");
    assert_eq!(arn.to_string(), arn.string());
    assert_eq!(tid("1", "webhook").to_arn("").string(), "arn:minio:sqs::1:webhook", "an empty region stays empty");
    assert_eq!(ARN::default().string(), "", "the zero ARN prints as nothing");
}

#[test]
fn parsing_an_arn_recovers_region_id_and_type() {
    let arn = parse_arn("arn:minio:sqs:eu-west-1:orders:kafka").unwrap();
    assert_eq!(
        (arn.region.as_str(), arn.target_id.id.as_str(), arn.target_id.name.as_str()),
        ("eu-west-1", "orders", "kafka")
    );
    assert_eq!(parse_arn("arn:minio:sqs::1:webhook").unwrap().region, "");
}

#[test]
fn malformed_arns_are_refused() {
    let bad = [
        "",
        "arn:aws:sqs:us-east-1:1:webhook",
        "arn:minio:sqs:us-east-1:1",
        "arn:minio:sqs:us-east-1:1:webhook:extra",
        "arn:minio:sqs",
    ];
    for test_bad in bad {
        let error = parse_arn(test_bad).expect_err(test_bad);
        assert!(is_event_error(&error) && error.to_string().contains(test_bad), "{test_bad}: {error}");
    }
}

#[test]
fn the_xml_and_serde_forms_of_an_arn_are_its_string() {
    let arn = tid("1", "webhook").to_arn("us-east-1");
    let json = serde_json::to_string(&arn).unwrap();
    assert_eq!(json, r#""arn:minio:sqs:us-east-1:1:webhook""#);
    assert_eq!(serde_json::from_str::<ARN>(&json).unwrap(), arn);
    assert!(serde_json::from_str::<ARN>(r#""nonsense""#).is_err());
}

#[test]
fn target_ids_are_id_colon_name() {
    let id = parse_target_id("primary:amqp").unwrap();
    assert_eq!((id.id.as_str(), id.name.as_str(), id.string().as_str()), ("primary", "amqp", "primary:amqp"));
    assert_eq!(id.to_string(), "primary:amqp");
    for bad in ["", "solo", "a:b:c"] {
        assert!(parse_target_id(bad).is_err(), "{bad}");
    }
}

#[test]
fn target_id_json_round_trips() {
    let id = tid("primary", "amqp");
    let json = serde_json::to_string(&id).unwrap();
    assert_eq!(json, r#""primary:amqp""#);
    assert_eq!(serde_json::from_str::<TargetID>(&json).unwrap(), id);
    assert!(serde_json::from_str::<TargetID>(r#""no-colon""#).is_err());
    assert!(serde_json::from_str::<TargetID>("{}").is_err());
}

#[test]
fn target_id_sets_union_and_subtract() {
    let (test_tid, second_tid, third_tid) = (tid("1", "x"), tid("2", "x"), tid("3", "x"));
    let left = new_target_id_set(&[test_tid.clone(), second_tid.clone()]);
    let right = new_target_id_set(&[second_tid, third_tid]);
    let union = left.union(&right);
    assert_eq!(union.len(), 3);
    let diff = left.difference(&right);
    assert!(diff.len() == 1 && diff.contains(&test_tid));
    let copy = left.duplicate();
    assert_eq!(copy, left);
    assert!(new_target_id_set(&[]).is_empty());
}
