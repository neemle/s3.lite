//! Bucket notification configuration: AWS `NotificationConfiguration` documents, validation against a target
//! lookup, region handling and the derived rules map.
use super::common::*;
use s3lite_bucket_rules::internal::event::*;
use std::sync::Arc;

const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

fn queue(id: &str, arn: &str, events: &[&str], filter: &str) -> String {
    let ev: String = events.iter().map(|e| format!("<Event>{e}</Event>")).collect();
    format!("<QueueConfiguration><Id>{id}</Id>{filter}<Queue>{arn}</Queue>{ev}</QueueConfiguration>")
}

fn filter(rules: &[(&str, &str)]) -> String {
    let rs: String =
        rules.iter().map(|(n, v)| format!("<FilterRule><Name>{n}</Name><Value>{v}</Value></FilterRule>")).collect();
    format!("<Filter><S3Key>{rs}</S3Key></Filter>")
}

fn doc(body: &str) -> String {
    format!(r#"<NotificationConfiguration xmlns="{NS}">{body}</NotificationConfiguration>"#)
}

fn parse(body: &str, region: &str, targets: &Targets) -> anyhow::Result<Config> {
    ParseConfig(doc(body).as_bytes(), region, targets)
}

fn known() -> Targets {
    Targets::of(&[tid("1", "webhook")])
}

const ARN1: &str = "arn:minio:sqs::1:webhook";

#[test]
fn an_aws_shaped_document_parses_and_builds_the_rules_map() {
    let body = queue(
        "q1",
        ARN1,
        &["s3:ObjectCreated:*", "s3:ObjectRemoved:Delete"],
        &filter(&[("prefix", "images/"), ("suffix", ".jpg")]),
    );
    let cfg = parse(&body, "", &known()).unwrap();
    assert_eq!(cfg.XMLNS, NS);
    assert_eq!(cfg.QueueList.len(), 1);
    let map = cfg.ToRulesMap();
    assert!(map.MatchSimple(ObjectCreatedPut, "images/cat.jpg"));
    assert!(map.MatchSimple(ObjectRemovedDelete, "images/cat.jpg"));
    assert!(!map.MatchSimple(ObjectCreatedPut, "images/cat.png"));
    assert!(!map.MatchSimple(ObjectRemovedDeleteMarkerCreated, "images/cat.jpg"));
    assert_eq!(map.Match(ObjectCreatedPut, "images/cat.jpg").len(), 1);
}

#[test]
fn the_server_region_is_stamped_on_every_arn() {
    let cfg = parse(&queue("q", ARN1, &["s3:ObjectCreated:*"], ""), "us-east-1", &known()).unwrap();
    assert_eq!(cfg.QueueList[0].ARN.String(), "arn:minio:sqs:us-east-1:1:webhook");
}

#[test]
fn validation_checks_target_existence_and_region() {
    let body = queue("q", "arn:minio:sqs:us-east-1:1:webhook", &["s3:ObjectCreated:*"], "");
    let cfg = parse(&body, "us-east-1", &known()).unwrap();
    cfg.Validate("us-east-1", &known()).unwrap();
    cfg.Validate("", &known()).unwrap();
    let err = cfg.Validate("eu-west-1", &known()).expect_err("foreign region");
    assert!(err.to_string().contains("us-east-1"), "{err}");
    let err = cfg.Validate("us-east-1", &Targets::of(&[])).expect_err("unknown target");
    assert!(IsEventError(&err) && err.to_string().contains("arn:minio:sqs:us-east-1:1:webhook"), "{err}");
}

#[test]
fn parse_config_rejects_a_queue_whose_target_does_not_exist() {
    let body = queue("q", "arn:minio:sqs::9:kafka", &["s3:ObjectCreated:*"], "");
    let err = parse(&body, "", &known()).expect_err("no such target");
    assert!(err.to_string().contains("9:kafka"), "{err}");
}

#[test]
fn the_lookup_may_be_shared_or_borrowed() {
    let shared = Arc::new(known());
    let by_ref = &known();
    let body = queue("q", ARN1, &["s3:ObjectCreated:*"], "");
    ParseConfig(doc(&body).as_bytes(), "", &shared).unwrap();
    ParseConfig(doc(&body).as_bytes(), "", by_ref).unwrap();
    let dynamic: &dyn TargetLookup = &known();
    ParseConfig(doc(&body).as_bytes(), "", dynamic).unwrap();
}

#[test]
fn an_empty_notification_configuration_clears_the_bucket_rules() {
    let cfg = parse("", "", &known()).unwrap();
    assert!(cfg.QueueList.is_empty());
    assert!(cfg.ToRulesMap().is_empty());
}

#[test]
fn structural_errors_name_what_is_wrong() {
    let ev = ["s3:ObjectCreated:*"];
    let dup_events = queue("q", ARN1, &["s3:ObjectCreated:Put", "s3:ObjectCreated:Put"], "");
    let dup_prefix = queue("q", ARN1, &ev, &filter(&[("prefix", "a"), ("prefix", "b")]));
    let dup_suffix = queue("q", ARN1, &ev, &filter(&[("suffix", "a"), ("suffix", "b")]));
    let bad_name = queue("q", ARN1, &ev, &filter(&[("middle", "a")]));
    let no_events = queue("q", ARN1, &[], "");
    let bad_event = queue("q", ARN1, &["s3:Nope"], "");
    let same_twice = format!("{}{}", queue("q", ARN1, &ev, ""), queue("q", ARN1, &ev, ""));
    let lambda = "<CloudFunctionConfiguration><Id>x</Id><CloudFunction>f</CloudFunction></CloudFunctionConfiguration>";
    let cases: Vec<(&str, String, &str)> = vec![
        ("duplicate event", dup_events, "Duplicate event name"),
        ("duplicate prefix", dup_prefix, "more than one prefix"),
        ("duplicate suffix", dup_suffix, "more than one suffix"),
        ("filter name", bad_name, "middle"),
        ("no events", no_events, "missing event name"),
        ("unknown event", bad_event, "s3:Nope"),
        ("same queue twice", same_twice, "duplicate queue"),
        ("lambda", lambda.to_string(), "not supported"),
    ];
    for (name, body, needle) in cases {
        let err = parse(&body, "", &known()).expect_err(name);
        assert!(err.to_string().to_lowercase().contains(&needle.to_lowercase()), "{name}: {err}");
    }
}

#[test]
fn filter_values_are_validated() {
    for ok in ["images/2024/", "a//b", ""] {
        assert!(ValidateFilterRuleValue(ok).is_ok(), "{ok:?}");
    }
    for bad in [".", "..", "a/./b", "a/../b", "a\\b"] {
        assert!(ValidateFilterRuleValue(bad).is_err(), "{bad:?}");
    }
    assert!(ValidateFilterRuleValue(&"x".repeat(1025)).is_err(), "longer than a key");
}

#[test]
fn serializing_a_configuration_keeps_the_aws_element_names() {
    let body = queue("q", ARN1, &["s3:ObjectCreated:*"], &filter(&[("prefix", "images/")]));
    let cfg = parse(&body, "", &known()).unwrap();
    let xml = quick_xml::se::to_string(&cfg).unwrap();
    for part in [
        "<NotificationConfiguration",
        "<QueueConfiguration>",
        "<Queue>arn:minio:sqs::1:webhook</Queue>",
        "<Event>s3:ObjectCreated:*</Event>",
        "<Name>prefix</Name>",
        "<Value>images/</Value>",
    ] {
        assert!(xml.contains(part), "{part} in {xml}");
    }
    assert_eq!(ParseConfig(xml.as_bytes(), "", &known()).unwrap(), cfg);
}
