//! Notification ARNs and target IDs.
use super::common::tid;
use s3lite_bucket_rules::internal::event::*;

#[test]
fn an_arn_prints_as_the_sqs_resource_name() {
    let arn = tid("1", "webhook").ToARN("us-east-1");
    assert_eq!(arn.String(), "arn:minio:sqs:us-east-1:1:webhook");
    assert_eq!(arn.to_string(), arn.String());
    assert_eq!(tid("1", "webhook").ToARN("").String(), "arn:minio:sqs::1:webhook", "an empty region stays empty");
    assert_eq!(ARN::default().String(), "", "the zero ARN prints as nothing");
}

#[test]
fn parsing_an_arn_recovers_region_id_and_type() {
    let arn = parseARN("arn:minio:sqs:eu-west-1:orders:kafka").unwrap();
    assert_eq!(
        (arn.region.as_str(), arn.TargetID.ID.as_str(), arn.TargetID.Name.as_str()),
        ("eu-west-1", "orders", "kafka")
    );
    assert_eq!(parseARN("arn:minio:sqs::1:webhook").unwrap().region, "");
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
    for s in bad {
        let err = parseARN(s).expect_err(s);
        assert!(IsEventError(&err) && err.to_string().contains(s), "{s}: {err}");
    }
}

#[test]
fn the_xml_and_serde_forms_of_an_arn_are_its_string() {
    let arn = tid("1", "webhook").ToARN("us-east-1");
    assert_eq!(arn.MarshalXML("Queue").unwrap(), "<Queue>arn:minio:sqs:us-east-1:1:webhook</Queue>");
    let mut back = ARN::default();
    back.UnmarshalXML("arn:minio:sqs:us-east-1:1:webhook").unwrap();
    assert_eq!(back, arn);
    assert!(back.UnmarshalXML("nonsense").is_err());
    assert_eq!(back, arn, "a failed parse keeps the old value");
    let json = serde_json::to_string(&arn).unwrap();
    assert_eq!(serde_json::from_str::<ARN>(&json).unwrap(), arn);
}

#[test]
fn target_ids_are_id_colon_name() {
    let id = parseTargetID("primary:amqp").unwrap();
    assert_eq!((id.ID.as_str(), id.Name.as_str(), id.String().as_str()), ("primary", "amqp", "primary:amqp"));
    assert_eq!(id.to_string(), "primary:amqp");
    for bad in ["", "solo", "a:b:c"] {
        assert!(parseTargetID(bad).is_err(), "{bad}");
    }
}

#[test]
fn target_id_json_round_trips() {
    let id = tid("primary", "amqp");
    let json = id.MarshalJSON().unwrap();
    assert_eq!(json, br#""primary:amqp""#);
    let mut back = TargetID::default();
    back.UnmarshalJSON(&json).unwrap();
    assert_eq!(back, id);
    assert!(back.UnmarshalJSON(br#""no-colon""#).is_err());
    assert!(back.UnmarshalJSON(b"{}").is_err());
    assert_eq!(back, id);
    assert_eq!(serde_json::from_str::<TargetID>(&String::from_utf8(json).unwrap()).unwrap(), id);
}

#[test]
fn target_id_sets_union_and_subtract() {
    let (a, b, c) = (tid("1", "x"), tid("2", "x"), tid("3", "x"));
    let left = NewTargetIDSet(&[a.clone(), b.clone()]);
    let right = NewTargetIDSet(&[b.clone(), c.clone()]);
    let union = left.Union(&right);
    assert_eq!(union.len(), 3);
    let diff = left.Difference(&right);
    assert!(diff.len() == 1 && diff.contains(&a));
    let copy = left.Clone();
    assert_eq!(copy, left);
    assert!(NewTargetIDSet(&[]).is_empty());
}
