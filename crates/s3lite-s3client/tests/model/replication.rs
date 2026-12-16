//! The rules of a replication configuration: added, edited and removed by ID, with priorities of their own.
use s3lite_s3client::replication::{Config, MetricName, RuleSpec};

fn spec(id: &str, priority: i32) -> RuleSpec {
    RuleSpec {
        id: id.into(),
        priority,
        destination_arn: format!("arn:{id}"),
    }
}

fn two_rules() -> Config {
    let mut config = Config::default();
    config.add_rule(&spec("first", 1)).expect("added");
    config.add_rule(&spec("second", 2)).expect("added");
    config
}

#[test]
fn an_added_rule_is_enabled_for_everything() {
    let config = two_rules();
    let rule = &config.rules[0];
    assert_eq!(
        (rule.id.as_str(), rule.priority, rule.status.as_str()),
        ("first", 1, "Enabled")
    );
    assert_eq!(rule.destination.bucket, "arn:first");
    assert_eq!(rule.existing_object_replication.status, "Enabled");
    assert_eq!(rule.delete_replication.status, "Enabled");
}

#[test]
fn an_id_or_a_priority_in_use_is_refused() {
    let mut config = two_rules();
    let same_id = config.add_rule(&spec("first", 3)).unwrap_err();
    assert_eq!(same_id.to_string(), "a rule exists with this ID");
    let same_priority = config.add_rule(&spec("third", 2)).unwrap_err();
    assert_eq!(same_priority.to_string(), "a rule exists with this priority");
    assert_eq!(config.rules.len(), 2);
}

#[test]
fn a_rule_is_edited_by_its_id() {
    let mut config = two_rules();
    config.edit_rule(&spec("first", 5)).expect("edited");
    assert_eq!(config.rules[0].priority, 5);
    let taken = config.edit_rule(&spec("first", 2)).unwrap_err();
    assert_eq!(taken.to_string(), "a rule exists with this priority");
    let unknown = config.edit_rule(&spec("none", 9)).unwrap_err();
    assert!(unknown.to_string().contains("none"), "{unknown}");
}

#[test]
fn a_rule_is_removed_once() {
    let mut config = two_rules();
    config.remove_rule("first").expect("removed");
    let again = config.remove_rule("first").unwrap_err();
    assert_eq!(again.to_string(), "rule with given ID not found");
    assert_eq!(config.rules.len(), 1);
}

#[test]
fn the_name_of_a_metric_is_its_text() {
    let text = String::from("total");
    let names = [
        MetricName::from("total"),
        MetricName::from(&text),
        MetricName::from(text.clone()),
    ];
    for name in names {
        assert_eq!(name.to_string(), "total");
    }
}
