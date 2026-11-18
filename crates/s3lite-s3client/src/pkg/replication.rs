//! s3client/pkg/replication -- bucket replication configuration (client side model).
#![warn(unused_must_use)]
use crate::prelude::*;

// Error is the error type for this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub fn new(message: &str) -> Error {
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
pub const ENABLED: &str = "Enabled";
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

pub const TOTAL: &str = "Total";

// OptionType specifies operation to be performed on config
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptionType(pub i32);

// AddOption specifies addition of rule to config
pub const ADD_OPTION: OptionType = OptionType(0);

// Options represents options to set a replication configuration rule
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub op: OptionType,
    pub role_arn: String,
    pub id: String,
    pub prefix: String,
    pub rule_status: String,
    pub priority: String,
    pub tag_string: String,
    pub storage_class: String,
    pub dest_bucket: String,
    pub is_tag_set: bool,
    pub is_sc_set: bool,
    pub replicate_deletes: String, // replicate versioned deletes
    pub replicate_delete_markers: String, // replicate soft deletes
    pub replica_sync: String, // replicate replica metadata modifications
    pub existing_object_replicate: String,
}

// Tags returns a slice of tags for a rule
impl Options {
    pub fn tags(&self) -> Result<Vec<Tag>> {
        let mut tags = Vec::new();
        let ts = self.tag_string.trim();
        if ts == "" {
            return Ok(tags);
        }
        for (k, value) in url::form_urlencoded::parse(ts.as_bytes()) {
            tags.push(Tag { key: k.into_owned(), value: value.into_owned() });
        }
        Ok(tags)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "Key", default)]
    pub key: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}

impl Tag {
    pub fn is_blank(&self) -> bool {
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
    pub fn is_empty(&self) -> bool {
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

// NewConfig returns a new empty Config
pub fn new_config() -> Config {
    Config::default()
}

// ruleStatusOf maps Options.RuleStatus (S3 client: "enable" | "disable") to the status of the rule; an already spelled out
// Enabled / Disabled is kept, an empty value means Enabled.
fn rule_status_of(text: &str) -> Result<String> {
    match text {
        "" | "enable" | "Enabled" => Ok(ENABLED.to_string()),
        "disable" | "Disabled" => Ok(DISABLED.to_string()),
        _ => Err(Error::new("rule state should be either [enable|disable]").into()),
    }
}

fn priority_of(text: &str) -> Result<i32> {
    Ok(text.trim().parse::<i32>().map_err(|_| Error::new("invalid priority"))?)
}

/// The destination (bucket, optional storage class) and the ID of a new rule; a new rule without ID gets a UUID.
fn fill_destination(rule: &mut Rule, opts: &Options) -> Result<()> {
    if opts.dest_bucket == "" {
        return Err(Error::new("destination bucket needed").into());
    }
    rule.destination.bucket = opts.dest_bucket.clone();
    if opts.storage_class != "" {
        rule.destination.storage_class = opts.storage_class.clone();
    }
    if opts.id == "" {
        rule.id = uuid::Uuid::new_v4().to_string();
    }
    Ok(())
}

/// A new rule replicates neither delete markers, deletes nor existing objects, but replica modifications.
fn set_disabled_defaults(rule: &mut Rule) {
    rule.delete_marker_replication.status = DISABLED.to_string();
    rule.delete_replication.status = DISABLED.to_string();
    rule.existing_object_replication.status = DISABLED.to_string();
    rule.source_selection_criteria.replica_modifications.status = ENABLED.to_string();
}

impl Config {
    // AddRule adds a new rule to existing replication config right before the comparison does not match.
    pub fn add_rule(&mut self, opts: &Options) -> Result<()> {
        let priority = priority_of(&opts.priority)?;
        let mut new_rule = Rule {
            id: opts.id.clone(),
            priority: priority,
            status: rule_status_of(&opts.rule_status)?,
            ..Default::default()
        };
        if self.rules.is_empty() && opts.role_arn != "" {
            self.role = opts.role_arn.clone();
        }
        fill_destination(&mut new_rule, opts)?;
        self.check_rule_is_new(&new_rule)?;
        new_rule.filter = self.build_filter(opts)?;
        new_rule.prefix = String::new();
        set_disabled_defaults(&mut new_rule);
        apply_toggles(&mut new_rule, opts)?;
        self.rules.push(new_rule);
        Ok(())
    }

    /// No other rule has the ID or the priority of the new rule.
    fn check_rule_is_new(&self, new_rule: &Rule) -> Result<()> {
        for rule in self.rules.iter() {
            if rule.id == new_rule.id {
                return Err(Error::new("a rule exists with this ID").into());
            }
            if rule.priority == new_rule.priority {
                return Err(Error::new("a rule exists with this priority").into());
            }
        }
        Ok(())
    }

    fn build_filter(&self, opts: &Options) -> Result<Filter> {
        let tags = opts.tags()?;
        let mut f = Filter::default();
        if opts.prefix != "" && !tags.is_empty() {
            f.and = And { prefix: opts.prefix.clone(), tags: tags };
        } else if tags.len() > 1 {
            f.and = And { prefix: String::new(), tags: tags };
        } else if tags.len() == 1 {
            f.tag = tags.into_iter().next().unwrap();
        } else {
            f.prefix = opts.prefix.clone();
        }
        Ok(f)
    }

    // EditRule modifies an existing rule in replication config
    pub fn edit_rule(&mut self, opts: &Options) -> Result<()> {
        if opts.id == "" {
            return Err(Error::new("rule ID missing").into());
        }
        let Some(r_idx) = self.rules.iter().position(|rule| rule.id == opts.id) else {
            return Err(Error::new(&format!("rule with ID {} not found in replication configuration", opts.id)).into());
        };
        let new_priority = if opts.priority != "" { priority_of(&opts.priority)? } else { self.rules[r_idx].priority };
        if self.rules.iter().enumerate().any(|(i, rule)| i != r_idx && rule.priority == new_priority) {
            return Err(Error::new("a rule exists with this priority").into());
        }
        let mut rule = self.rules[r_idx].clone();
        rule.priority = new_priority;
        self.apply_edits(&mut rule, opts)?;
        apply_toggles(&mut rule, opts)?;
        self.rules[r_idx] = rule;
        Ok(())
    }

    /// Applies the status, destination and filter changes that the options ask for.
    fn apply_edits(&self, rule: &mut Rule, opts: &Options) -> Result<()> {
        if opts.rule_status != "" {
            rule.status = rule_status_of(&opts.rule_status)?;
        }
        if opts.dest_bucket != "" {
            rule.destination.bucket = opts.dest_bucket.clone();
        }
        if opts.is_sc_set {
            rule.destination.storage_class = opts.storage_class.clone();
        }
        if opts.prefix != "" || opts.is_tag_set {
            rule.filter = self.build_filter(opts)?;
        }
        Ok(())
    }

    // RemoveRule removes a rule from replication config.
    pub fn remove_rule(&mut self, opts: &Options) -> Result<()> {
        if opts.id == "" {
            return Err(Error::new("rule ID missing").into());
        }
        let before = self.rules.len();
        self.rules.retain(|rule| rule.id != opts.id);
        if self.rules.len() == before {
            return Err(Error::new("rule with given ID not found").into());
        }
        if self.rules.is_empty() {
            self.role = String::new();
        }
        Ok(())
    }
}

fn apply_toggles(rule: &mut Rule, opts: &Options) -> Result<()> {
    let to_status = |text: &str| -> Result<Option<String>> {
        match text.to_lowercase().as_str() {
            "" => Ok(None),
            "enable" | "enabled" => Ok(Some(ENABLED.to_string())),
            "disable" | "disabled" => Ok(Some(DISABLED.to_string())),
            other => Err(anyhow::Error::new(Error::new(&format!("invalid value {other}: should be enable or disable")))),
        }
    };
    if let Some(status) = to_status(&opts.replicate_deletes)? {
        rule.delete_replication.status = status;
    }
    if let Some(status) = to_status(&opts.replicate_delete_markers)? {
        rule.delete_marker_replication.status = status;
    }
    if let Some(status) = to_status(&opts.replica_sync)? {
        rule.source_selection_criteria.replica_modifications.status = status;
    }
    if let Some(status) = to_status(&opts.existing_object_replicate)? {
        rule.existing_object_replication.status = status;
    }
    Ok(())
}

// TODO(port): replication metrics / resync structures of S3 client pkg/replication (Metrics, Stats, ...)
// are not ported; add when call sites need them.
