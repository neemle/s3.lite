//! Lifecycle configuration documents: AWS-shaped XML in, validation, XML out.
use crate::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::lifecycle::{
    Lifecycle, error, parse_lifecycle_config, parse_lifecycle_config_with_id, rule,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_bucket_rules::internal::bucket::object::lock;

const EXPIRE_LOGS: &str = "<Rule><ID>expire-logs</ID><Filter><Prefix>logs/</Prefix></Filter><Status>Enabled</Status>\
    <Expiration><Days>30</Days></Expiration></Rule>";
const TIERING: &str =
    "<Rule><ID>tiering</ID><Filter><And><Prefix>data/</Prefix><Tag><Key>tier</Key><Value>cold</Value></Tag>\
    </And></Filter><Status>Enabled</Status><Transition><Days>90</Days><StorageClass>GLACIER</StorageClass></Transition>\
    <NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays><NewerNoncurrentVersions>3</NewerNoncurrentVersions>\
    </NoncurrentVersionExpiration></Rule>";

fn parse(rules: &str) -> anyhow::Result<Lifecycle> {
    let doc = s3_doc("LifecycleConfiguration", rules);
    parse_lifecycle_config(doc.as_bytes())
}

fn no_lock() -> lock::Retention {
    lock::Retention::default()
}

#[test]
fn marshalling_and_parsing_again_is_stable() {
    let lc = parse(&format!("{EXPIRE_LOGS}{TIERING}")).unwrap();
    let first = lc.marshal_xml_bytes().unwrap();
    let again = Lifecycle::unmarshal_xml_bytes(&first).unwrap();
    assert_eq!(again.rules.len(), 2);
    assert_eq!(again.marshal_xml_bytes().unwrap(), first, "serialization is a fixed point");
    let text = String::from_utf8(first).unwrap();
    assert!(text.starts_with("<LifecycleConfiguration"), "{text}");
    assert!(text.contains("<ID>expire-logs</ID>") && text.contains("<StorageClass>GLACIER</StorageClass>"), "{text}");
}

#[test]
fn the_bucket_lifecycle_configuration_root_name_is_accepted_too() {
    let doc = s3_doc("BucketLifecycleConfiguration", EXPIRE_LOGS);
    assert_eq!(parse_lifecycle_config(doc.as_bytes()).unwrap().rules.len(), 1);
}

#[test]
fn rules_without_an_id_get_a_generated_one_only_in_the_with_id_parser() {
    let doc = s3_doc(
        "LifecycleConfiguration",
        "<Rule><Filter><Prefix></Prefix></Filter><Status>Enabled</Status>         <Expiration><Days>1</Days></Expiration></Rule>",
    );
    assert_eq!(parse_lifecycle_config(doc.as_bytes()).unwrap().rules[0].id, "");
    let id = parse_lifecycle_config_with_id(doc.as_bytes()).unwrap().rules.remove(0).id;
    assert_eq!(id.len(), 36, "a v4 uuid: {id}");
}

#[test]
fn validation_rejects_the_documented_invalid_configurations() {
    let dup = format!("{EXPIRE_LOGS}{EXPIRE_LOGS}");
    let cases: Vec<(&str, String, &str)> = vec![
        ("no rule", String::new(), "at least one rule"),
        ("duplicate id", dup, "Rule ID must be unique"),
        ("bad status", EXPIRE_LOGS.replace("Enabled", "Maybe"), "Status must be set to either Enabled or Disabled"),
        ("days zero", EXPIRE_LOGS.replace("<Days>30", "<Days>0"), "Days must be positive integer"),
    ];
    for (name, rules, needle) in cases {
        let error = parse(&rules).and_then(|lc| lc.ensure_valid(&no_lock())).expect_err(name);
        assert!(error.to_string().contains(needle), "{name}: {error}");
    }
}

#[test]
fn a_locked_bucket_rejects_rules_that_delete_all_versions() {
    let rule = EXPIRE_LOGS
        .replace("<Days>30</Days>", "<Days>30</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions>");
    let lc = parse(&rule).unwrap();
    lc.ensure_valid(&no_lock()).unwrap();
    let locked = lock::Retention { lock_enabled: true, ..Default::default() };
    assert!(lc.ensure_valid(&locked).is_err(), "all-versions expiry conflicts with object lock");
}

#[test]
fn more_than_a_thousand_rules_are_refused() {
    let many: String = (0..1001).map(|i| EXPIRE_LOGS.replace("expire-logs", &format!("r{i}"))).collect();
    let error = parse(&many).unwrap().ensure_valid(&no_lock()).expect_err("1001 rules");
    assert!(error.to_string().contains("1000"), "{error}");
}

#[test]
fn an_expiration_date_must_sit_on_midnight_utc() {
    let ok = EXPIRE_LOGS.replace("<Days>30</Days>", "<Date>2030-01-01T00:00:00Z</Date>");
    parse(&ok).unwrap().ensure_valid(&no_lock()).unwrap();
    let bad = EXPIRE_LOGS.replace("<Days>30</Days>", "<Date>2030-01-01T10:00:00Z</Date>");
    let error = parse(&bad).expect_err("the date is checked while parsing");
    assert!(error.to_string().contains("'Date' must be at midnight GMT"), "{error}");
}

#[test]
fn active_rule_detection_follows_the_prefix_and_the_status() {
    let lc = parse(EXPIRE_LOGS).unwrap();
    assert!(lc.has_active_rules(""));
    assert!(lc.has_active_rules("logs/2024/"));
    assert!(!lc.has_active_rules("data/"));
    let disabled = parse(&EXPIRE_LOGS.replace("<Status>Enabled", "<Status>Disabled")).unwrap();
    assert!(!disabled.has_active_rules(""));
}

#[test]
fn the_retired_access_tier_quota_element_is_dropped_on_parse() {
    let doc = s3_doc("LifecycleConfiguration", &format!("{EXPIRE_LOGS}<AccessTierQuota><x>1</x></AccessTierQuota>"));
    assert_eq!(parse_lifecycle_config(doc.as_bytes()).unwrap().rules.len(), 1);
}
