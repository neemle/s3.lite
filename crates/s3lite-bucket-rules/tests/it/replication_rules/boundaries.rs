use s3lite_bucket_rules::internal::bucket::replication::Destination;
use crate::replication_rules::are_validated::{parse, rule_xml};

#[test]
fn replication_rules_and_destinations_at_their_limits() {
    let destination = |class: &str| Destination { bucket: "dest".into(), storage_class: class.into(), arn: "arn:aws:s3:::dest".into() };
    for class in ["", "STANDARD", "REDUCED_REDUNDANCY"] {
        assert!(destination(class).is_valid(), "{class:?}");
    }
    assert_eq!(destination("STANDARD").to_string(), "arn:aws:s3:::dest");

    let tags = "<And><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>b</Key><Value>2</Value></Tag></And>";
    let enabled = rule_xml("r", 1, tags, "").replace(
        "<DeleteMarkerReplication><Status>Disabled</Status>",
        "<DeleteMarkerReplication><Status>Enabled</Status>",
    );
    let config = parse(&enabled).expect("parse");
    let error = config.rules[0].ensure_valid("src", false).expect_err("delete markers cannot follow a tag filter");
    assert!(error.to_string().contains("Tag"), "{error}");
}
