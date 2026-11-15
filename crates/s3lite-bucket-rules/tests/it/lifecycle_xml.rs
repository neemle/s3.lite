//! Lifecycle configuration documents: AWS-shaped XML in, validation, XML out.
use super::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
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
    ParseLifecycleConfig(doc.as_bytes())
}

fn no_lock() -> lock::Retention {
    lock::Retention::default()
}

#[test]
fn an_expiration_rule_parses_with_its_fields() {
    let lc = parse(EXPIRE_LOGS).unwrap();
    lc.Validate(&no_lock()).unwrap();
    assert_eq!(lc.Rules.len(), 1);
    let r = &lc.Rules[0];
    assert_eq!((r.ID.as_str(), r.Status.as_str(), r.GetPrefix().as_str()), ("expire-logs", Enabled, "logs/"));
    assert_eq!(r.Expiration.Days.0, 30);
    assert!(lc.HasExpiry());
    assert!(!lc.HasTransition());
}

#[test]
fn a_filter_with_and_carries_prefix_tags_transition_and_noncurrent_limits() {
    let lc = parse(TIERING).unwrap();
    lc.Validate(&no_lock()).unwrap();
    let r = &lc.Rules[0];
    assert_eq!(r.GetPrefix(), "data/");
    assert_eq!(r.Tags(), "tier=cold");
    assert_eq!((r.Transition.Days.0, r.Transition.StorageClass.as_str()), (90, "GLACIER"));
    assert_eq!(r.NoncurrentVersionExpiration.NoncurrentDays.0, 7);
    assert_eq!(r.NoncurrentVersionExpiration.NewerNoncurrentVersions, 3);
    assert!(lc.HasTransition());
}

#[test]
fn marshalling_and_parsing_again_is_stable() {
    let lc = parse(&format!("{EXPIRE_LOGS}{TIERING}")).unwrap();
    let first = lc.MarshalXMLBytes().unwrap();
    let again = Lifecycle::UnmarshalXMLBytes(&first).unwrap();
    assert_eq!(again.Rules.len(), 2);
    assert_eq!(again.MarshalXMLBytes().unwrap(), first, "serialization is a fixed point");
    let text = String::from_utf8(first).unwrap();
    assert!(text.starts_with("<LifecycleConfiguration"), "{text}");
    assert!(text.contains("<ID>expire-logs</ID>") && text.contains("<StorageClass>GLACIER</StorageClass>"), "{text}");
}

#[test]
fn the_bucket_lifecycle_configuration_root_name_is_accepted_too() {
    let doc = s3_doc("BucketLifecycleConfiguration", EXPIRE_LOGS);
    assert_eq!(ParseLifecycleConfig(doc.as_bytes()).unwrap().Rules.len(), 1);
}

#[test]
fn rules_without_an_id_get_a_generated_one_only_in_the_with_id_parser() {
    let doc = s3_doc(
        "LifecycleConfiguration",
        "<Rule><Filter><Prefix></Prefix></Filter><Status>Enabled</Status>         <Expiration><Days>1</Days></Expiration></Rule>",
    );
    assert_eq!(ParseLifecycleConfig(doc.as_bytes()).unwrap().Rules[0].ID, "");
    let id = ParseLifecycleConfigWithID(doc.as_bytes()).unwrap().Rules.remove(0).ID;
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
        let err = parse(&rules).and_then(|lc| lc.Validate(&no_lock())).expect_err(name);
        assert!(err.to_string().contains(needle), "{name}: {err}");
    }
}

#[test]
fn a_locked_bucket_rejects_rules_that_delete_all_versions() {
    let rule = EXPIRE_LOGS
        .replace("<Days>30</Days>", "<Days>30</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions>");
    let lc = parse(&rule).unwrap();
    lc.Validate(&no_lock()).unwrap();
    let locked = lock::Retention { LockEnabled: true, ..Default::default() };
    assert!(lc.Validate(&locked).is_err(), "all-versions expiry conflicts with object lock");
}

#[test]
fn more_than_a_thousand_rules_are_refused() {
    let many: String = (0..1001).map(|i| EXPIRE_LOGS.replace("expire-logs", &format!("r{i}"))).collect();
    let err = parse(&many).unwrap().Validate(&no_lock()).expect_err("1001 rules");
    assert!(err.to_string().contains("1000"), "{err}");
}

#[test]
fn an_expiration_date_must_sit_on_midnight_utc() {
    let ok = EXPIRE_LOGS.replace("<Days>30</Days>", "<Date>2030-01-01T00:00:00Z</Date>");
    parse(&ok).unwrap().Validate(&no_lock()).unwrap();
    let bad = EXPIRE_LOGS.replace("<Days>30</Days>", "<Date>2030-01-01T10:00:00Z</Date>");
    let err = parse(&bad).expect_err("the date is checked while parsing");
    assert!(err.to_string().contains("'Date' must be at midnight GMT"), "{err}");
}

#[test]
fn active_rule_detection_follows_the_prefix_and_the_status() {
    let lc = parse(EXPIRE_LOGS).unwrap();
    assert!(lc.HasActiveRules(""));
    assert!(lc.HasActiveRules("logs/2024/"));
    assert!(!lc.HasActiveRules("data/"));
    let disabled = parse(&EXPIRE_LOGS.replace("<Status>Enabled", "<Status>Disabled")).unwrap();
    assert!(!disabled.HasActiveRules(""));
}

#[test]
fn the_retired_access_tier_quota_element_is_dropped_on_parse() {
    let doc = s3_doc("LifecycleConfiguration", &format!("{EXPIRE_LOGS}<AccessTierQuota><x>1</x></AccessTierQuota>"));
    assert_eq!(ParseLifecycleConfig(doc.as_bytes()).unwrap().Rules.len(), 1);
}
