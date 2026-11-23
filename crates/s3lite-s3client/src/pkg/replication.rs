//! s3client/pkg/replication -- bucket replication configuration (client side model).
#![warn(unused_must_use)]
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;

// Error is the error type for this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub(crate) fn new(message: &str) -> Error {
        Error(message.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for Error {}

// Status represents Enabled/Disabled status
pub(crate) const ENABLED: &str = "Enabled";
pub const DISABLED: &str = "Disabled";

// MetricName represents the name of a replication metric (xfer stats key).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MetricName(pub String);

impl From<String> for MetricName {
    fn from(text: String) -> Self {
        MetricName(text)
    }
}

impl From<&str> for MetricName {
    fn from(text: &str) -> Self {
        MetricName(text.to_string())
    }
}

impl From<&String> for MetricName {
    fn from(text: &String) -> Self {
        MetricName(text.clone())
    }
}

impl std::fmt::Display for MetricName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What a site replication rule is made of: its ID, its priority and the ARN of its destination. The rule is enabled and
/// replicates deletes, delete markers, replica modifications and existing objects.
#[derive(Debug, Clone, Default)]
pub struct RuleSpec {
    pub id: String,
    pub priority: i32,
    pub destination_arn: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "Key", default)]
    pub key: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}

impl Tag {
    pub(crate) fn is_blank(&self) -> bool {
        self.key == ""
    }
}

// And - a tag to combine a prefix and multiple tags for replication configuration rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct And {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Tag", default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
}

impl And {
    pub(crate) fn is_empty(&self) -> bool {
        self.prefix == "" && self.tags.is_empty()
    }
}

// Filter - a filter for a replication configuration Rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "And", default, skip_serializing_if = "And::is_empty")]
    pub and: And,
    #[serde(rename = "Tag", default, skip_serializing_if = "Tag::is_blank")]
    pub tag: Tag,
}

// Destination - destination in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    #[serde(rename = "Bucket", default)]
    pub bucket: String,
    #[serde(rename = "StorageClass", default, skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
}

// DeleteMarkerReplication - whether delete markers are replicated
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteMarkerReplication {
    #[serde(rename = "Status", default)]
    pub status: String, // should be set to "Disabled" by default
}

// DeleteReplication - whether versioned deletes are replicated
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteReplication {
    #[serde(rename = "Status", default)]
    pub status: String, // should be set to "Disabled" by default
}

// ReplicaModifications specifies if replica modification sync is enabled
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaModifications {
    #[serde(rename = "Status", default)]
    pub status: String, // should be set to "Enabled" by default
}

// SourceSelectionCriteria - specifies additional source selection criteria in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSelectionCriteria {
    #[serde(rename = "ReplicaModifications", default)]
    pub replica_modifications: ReplicaModifications,
}

// ExistingObjectReplication - whether existing object replication is enabled
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingObjectReplication {
    #[serde(rename = "Status", default)]
    pub status: String, // should be set to "Disabled" by default
}

// Rule - a rule for replication configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Rule")]
pub struct Rule {
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(rename = "Status", default)]
    pub status: String,
    #[serde(rename = "Priority", default)]
    pub priority: i32,
    #[serde(rename = "DeleteMarkerReplication", default)]
    pub delete_marker_replication: DeleteMarkerReplication,
    #[serde(rename = "DeleteReplication", default)]
    pub delete_replication: DeleteReplication,
    #[serde(rename = "Destination", default)]
    pub destination: Destination,
    #[serde(rename = "Filter", default)]
    pub filter: Filter,
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "SourceSelectionCriteria", default)]
    pub source_selection_criteria: SourceSelectionCriteria,
    #[serde(rename = "ExistingObjectReplication", default)]
    pub existing_object_replication: ExistingObjectReplication,
}

// Config - replication configuration specified in
// https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "ReplicationConfiguration")]
pub struct Config {
    #[serde(rename = "Rule", default)]
    pub rules: Vec<Rule>,
    #[serde(rename = "Role", default)]
    pub role: String,
}

impl RuleSpec {
    /// Makes `rule` the rule of this spec: ID, priority, destination and the enabled switches (its filter and its
    /// storage class stay as they are).
    fn apply_to(&self, rule: &mut Rule) {
        let enabled = || ENABLED.to_string();
        rule.id = self.id.clone();
        rule.priority = self.priority;
        rule.status = enabled();
        rule.destination.bucket = self.destination_arn.clone();
        rule.delete_marker_replication.status = enabled();
        rule.delete_replication.status = enabled();
        rule.source_selection_criteria.replica_modifications.status = enabled();
        rule.existing_object_replication.status = enabled();
    }
}

impl Config {
    /// AddRule appends the rule of `spec`; neither its ID nor its priority may be in use.
    pub fn add_rule(&mut self, spec: &RuleSpec) -> Result<()> {
        for rule in self.rules.iter() {
            if rule.id == spec.id {
                return Err(Error::new("a rule exists with this ID").into());
            }
            if rule.priority == spec.priority {
                return Err(Error::new("a rule exists with this priority").into());
            }
        }
        let mut rule = Rule::default();
        spec.apply_to(&mut rule);
        self.rules.push(rule);
        Ok(())
    }

    /// EditRule updates the rule with the ID of `spec`; its priority may not be the one of another rule.
    pub fn edit_rule(&mut self, spec: &RuleSpec) -> Result<()> {
        let Some(index) = self.rules.iter().position(|rule| rule.id == spec.id) else {
            return Err(Error::new(&format!("rule with ID {} not found in replication configuration", spec.id)).into());
        };
        if self.rules.iter().enumerate().any(|(other, rule)| other != index && rule.priority == spec.priority) {
            return Err(Error::new("a rule exists with this priority").into());
        }
        spec.apply_to(&mut self.rules[index]);
        Ok(())
    }

    /// RemoveRule removes the rule with the ID.
    pub fn remove_rule(&mut self, id: &str) -> Result<()> {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.id != id);
        if self.rules.len() == before {
            return Err(Error::new("rule with given ID not found").into());
        }
        Ok(())
    }
}
