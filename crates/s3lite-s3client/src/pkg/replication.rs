//! s3client/pkg/replication -- bucket replication configuration (client side model).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;

// Error is the error type for this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub fn new(msg: &str) -> Error {
        Error(msg.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for Error {}

// Status represents Enabled/Disabled status
pub const Enabled: &str = "Enabled";
pub const Disabled: &str = "Disabled";

// MetricName represents the name of a replication metric (xfer stats key).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MetricName(pub String);

impl From<String> for MetricName {
    fn from(s: String) -> Self {
        MetricName(s)
    }
}
impl From<&str> for MetricName {
    fn from(s: &str) -> Self {
        MetricName(s.to_string())
    }
}
impl From<&String> for MetricName {
    fn from(s: &String) -> Self {
        MetricName(s.clone())
    }
}
impl std::fmt::Display for MetricName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub const Total: &str = "Total";
pub const Transferred: &str = "Transferred";

// OptionType specifies operation to be performed on config
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptionType(pub i32);

// AddOption specifies addition of rule to config
pub const AddOption: OptionType = OptionType(0);
// SetOption specifies modification of existing rule to config
pub const SetOption: OptionType = OptionType(1);
// RemoveOption specifies rule options are for removing a rule
pub const RemoveOption: OptionType = OptionType(2);
// ImportOption is for getting current config
pub const ImportOption: OptionType = OptionType(3);

// Options represents options to set a replication configuration rule
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub Op: OptionType,
    pub RoleArn: String,
    pub ID: String,
    pub Prefix: String,
    pub RuleStatus: String,
    pub Priority: String,
    pub TagString: String,
    pub StorageClass: String,
    pub DestBucket: String,
    pub IsTagSet: bool,
    pub IsSCSet: bool,
    pub ReplicateDeletes: String, // replicate versioned deletes
    pub ReplicateDeleteMarkers: String, // replicate soft deletes
    pub ReplicaSync: String, // replicate replica metadata modifications
    pub ExistingObjectReplicate: String,
}

// Tags returns a slice of tags for a rule
impl Options {
    pub fn Tags(&self) -> Result<Vec<Tag>> {
        let mut tags = Vec::new();
        let ts = self.TagString.trim();
        if ts == "" {
            return Ok(tags);
        }
        for (k, v) in url::form_urlencoded::parse(ts.as_bytes()) {
            tags.push(Tag { Key: k.into_owned(), Value: v.into_owned() });
        }
        Ok(tags)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "Key", default)]
    pub Key: String,
    #[serde(rename = "Value", default)]
    pub Value: String,
}

impl Tag {
    pub fn IsEmpty(&self) -> bool {
        self.Key == ""
    }
}

// And - a tag to combine a prefix and multiple tags for replication configuration rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct And {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Tag", default, skip_serializing_if = "Vec::is_empty")]
    pub Tags: Vec<Tag>,
}

impl And {
    pub fn isEmpty(&self) -> bool {
        self.Prefix == "" && self.Tags.is_empty()
    }
}

// Filter - a filter for a replication configuration Rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "And", default, skip_serializing_if = "And::isEmpty")]
    pub And: And,
    #[serde(rename = "Tag", default, skip_serializing_if = "Tag::IsEmpty")]
    pub Tag: Tag,
}

// Destination - destination in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    #[serde(rename = "Bucket", default)]
    pub Bucket: String,
    #[serde(rename = "StorageClass", default, skip_serializing_if = "String::is_empty")]
    pub StorageClass: String,
}

// DeleteMarkerReplication - whether delete markers are replicated
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteMarkerReplication {
    #[serde(rename = "Status", default)]
    pub Status: String, // should be set to "Disabled" by default
}

// DeleteReplication - whether versioned deletes are replicated
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteReplication {
    #[serde(rename = "Status", default)]
    pub Status: String, // should be set to "Disabled" by default
}

// ReplicaModifications specifies if replica modification sync is enabled
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaModifications {
    #[serde(rename = "Status", default)]
    pub Status: String, // should be set to "Enabled" by default
}

// SourceSelectionCriteria - specifies additional source selection criteria in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSelectionCriteria {
    #[serde(rename = "ReplicaModifications", default)]
    pub ReplicaModifications: ReplicaModifications,
}

// ExistingObjectReplication - whether existing object replication is enabled
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingObjectReplication {
    #[serde(rename = "Status", default)]
    pub Status: String, // should be set to "Disabled" by default
}

// Rule - a rule for replication configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Rule")]
pub struct Rule {
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub ID: String,
    #[serde(rename = "Status", default)]
    pub Status: String,
    #[serde(rename = "Priority", default)]
    pub Priority: i32,
    #[serde(rename = "DeleteMarkerReplication", default)]
    pub DeleteMarkerReplication: DeleteMarkerReplication,
    #[serde(rename = "DeleteReplication", default)]
    pub DeleteReplication: DeleteReplication,
    #[serde(rename = "Destination", default)]
    pub Destination: Destination,
    #[serde(rename = "Filter", default)]
    pub Filter: Filter,
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "SourceSelectionCriteria", default)]
    pub SourceSelectionCriteria: SourceSelectionCriteria,
    #[serde(rename = "ExistingObjectReplication", default)]
    pub ExistingObjectReplication: ExistingObjectReplication,
}

// Config - replication configuration specified in
// https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "ReplicationConfiguration")]
pub struct Config {
    #[serde(rename = "Rule", default)]
    pub Rules: Vec<Rule>,
    #[serde(rename = "Role", default)]
    pub Role: String,
}

// NewConfig returns a new empty Config
pub fn NewConfig() -> Config {
    Config::default()
}

// ruleStatusOf maps Options.RuleStatus (S3 client: "enable" | "disable") to the status of the rule; an already spelled out
// Enabled / Disabled is kept, an empty value means Enabled.
fn ruleStatusOf(s: &str) -> Result<String> {
    match s {
        "" | "enable" | "Enabled" => Ok(Enabled.to_string()),
        "disable" | "Disabled" => Ok(Disabled.to_string()),
        _ => Err(Error::new("rule state should be either [enable|disable]").into()),
    }
}

fn priorityOf(s: &str) -> Result<i32> {
    Ok(s.trim().parse::<i32>().map_err(|_| Error::new("invalid priority"))?)
}

/// The destination (bucket, optional storage class) and the ID of a new rule; a new rule without ID gets a UUID.
fn fillDestination(rule: &mut Rule, opts: &Options) -> Result<()> {
    if opts.DestBucket == "" {
        return Err(Error::new("destination bucket needed").into());
    }
    rule.Destination.Bucket = opts.DestBucket.clone();
    if opts.StorageClass != "" {
        rule.Destination.StorageClass = opts.StorageClass.clone();
    }
    if opts.ID == "" {
        rule.ID = uuid::Uuid::new_v4().to_string();
    }
    Ok(())
}

/// A new rule replicates neither delete markers, deletes nor existing objects, but replica modifications.
fn setDisabledDefaults(rule: &mut Rule) {
    rule.DeleteMarkerReplication.Status = Disabled.to_string();
    rule.DeleteReplication.Status = Disabled.to_string();
    rule.ExistingObjectReplication.Status = Disabled.to_string();
    rule.SourceSelectionCriteria.ReplicaModifications.Status = Enabled.to_string();
}

impl Config {
    // AddRule adds a new rule to existing replication config right before the comparison does not match.
    pub fn AddRule(&mut self, opts: &Options) -> Result<()> {
        let priority = priorityOf(&opts.Priority)?;
        let mut newRule = Rule {
            ID: opts.ID.clone(),
            Priority: priority,
            Status: ruleStatusOf(&opts.RuleStatus)?,
            ..Default::default()
        };
        if self.Rules.is_empty() && opts.RoleArn != "" {
            self.Role = opts.RoleArn.clone();
        }
        fillDestination(&mut newRule, opts)?;
        self.checkRuleIsNew(&newRule)?;
        newRule.Filter = self.buildFilter(opts)?;
        newRule.Prefix = String::new();
        setDisabledDefaults(&mut newRule);
        applyToggles(&mut newRule, opts)?;
        self.Rules.push(newRule);
        Ok(())
    }

    /// No other rule has the ID or the priority of the new rule.
    fn checkRuleIsNew(&self, newRule: &Rule) -> Result<()> {
        for r in self.Rules.iter() {
            if r.ID == newRule.ID {
                return Err(Error::new("a rule exists with this ID").into());
            }
            if r.Priority == newRule.Priority {
                return Err(Error::new("a rule exists with this priority").into());
            }
        }
        Ok(())
    }

    fn buildFilter(&self, opts: &Options) -> Result<Filter> {
        let tags = opts.Tags()?;
        let mut f = Filter::default();
        if opts.Prefix != "" && !tags.is_empty() {
            f.And = And { Prefix: opts.Prefix.clone(), Tags: tags };
        } else if tags.len() > 1 {
            f.And = And { Prefix: String::new(), Tags: tags };
        } else if tags.len() == 1 {
            f.Tag = tags.into_iter().next().unwrap();
        } else {
            f.Prefix = opts.Prefix.clone();
        }
        Ok(f)
    }

    // EditRule modifies an existing rule in replication config
    pub fn EditRule(&mut self, opts: &Options) -> Result<()> {
        if opts.ID == "" {
            return Err(Error::new("rule ID missing").into());
        }
        let Some(rIdx) = self.Rules.iter().position(|r| r.ID == opts.ID) else {
            return Err(Error::new(&format!("rule with ID {} not found in replication configuration", opts.ID)).into());
        };
        let newPriority = if opts.Priority != "" { priorityOf(&opts.Priority)? } else { self.Rules[rIdx].Priority };
        if self.Rules.iter().enumerate().any(|(i, r)| i != rIdx && r.Priority == newPriority) {
            return Err(Error::new("a rule exists with this priority").into());
        }
        let mut rule = self.Rules[rIdx].clone();
        rule.Priority = newPriority;
        self.applyEdits(&mut rule, opts)?;
        applyToggles(&mut rule, opts)?;
        self.Rules[rIdx] = rule;
        Ok(())
    }

    /// Applies the status, destination and filter changes that the options ask for.
    fn applyEdits(&self, rule: &mut Rule, opts: &Options) -> Result<()> {
        if opts.RuleStatus != "" {
            rule.Status = ruleStatusOf(&opts.RuleStatus)?;
        }
        if opts.DestBucket != "" {
            rule.Destination.Bucket = opts.DestBucket.clone();
        }
        if opts.IsSCSet {
            rule.Destination.StorageClass = opts.StorageClass.clone();
        }
        if opts.Prefix != "" || opts.IsTagSet {
            rule.Filter = self.buildFilter(opts)?;
        }
        Ok(())
    }

    // RemoveRule removes a rule from replication config.
    pub fn RemoveRule(&mut self, opts: &Options) -> Result<()> {
        if opts.ID == "" {
            return Err(Error::new("rule ID missing").into());
        }
        let before = self.Rules.len();
        self.Rules.retain(|r| r.ID != opts.ID);
        if self.Rules.len() == before {
            return Err(Error::new("rule with given ID not found").into());
        }
        if self.Rules.is_empty() {
            self.Role = String::new();
        }
        Ok(())
    }
}

fn applyToggles(rule: &mut Rule, opts: &Options) -> Result<()> {
    let toStatus = |v: &str| -> Result<Option<String>> {
        match v.to_lowercase().as_str() {
            "" => Ok(None),
            "enable" | "enabled" => Ok(Some(Enabled.to_string())),
            "disable" | "disabled" => Ok(Some(Disabled.to_string())),
            other => Err(anyhow::Error::new(Error::new(&format!("invalid value {other}: should be enable or disable")))),
        }
    };
    if let Some(s) = toStatus(&opts.ReplicateDeletes)? {
        rule.DeleteReplication.Status = s;
    }
    if let Some(s) = toStatus(&opts.ReplicateDeleteMarkers)? {
        rule.DeleteMarkerReplication.Status = s;
    }
    if let Some(s) = toStatus(&opts.ReplicaSync)? {
        rule.SourceSelectionCriteria.ReplicaModifications.Status = s;
    }
    if let Some(s) = toStatus(&opts.ExistingObjectReplicate)? {
        rule.ExistingObjectReplication.Status = s;
    }
    Ok(())
}

// TODO(port): replication metrics / resync structures of S3 client pkg/replication (Metrics, Stats, ...)
// are not ported; add when call sites need them.
