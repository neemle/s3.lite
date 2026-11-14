//! PORT OF go-src/internal/bucket/replication/replication.go (294 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;
use std::io::Read;

pub static errReplicationTooManyRules: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Replication configuration allows a maximum of 1000 rules");
pub static errReplicationNoRule: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Replication configuration should have at least one rule");
pub static errReplicationUniquePriority: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Replication configuration has duplicate priority");
pub static errRoleArnMissingLegacy: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Missing required parameter `Role` in ReplicationConfiguration");
pub static errDestinationArnMissing: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Missing required parameter `Destination` in Replication rule");
pub static errInvalidSourceSelectionCriteria: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Invalid ReplicaModification status");
pub static errRoleArnPresentForMultipleTargets: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("`Role` should be empty in ReplicationConfiguration for multiple targets");

/// Config - replication configuration specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
// XMLName `xml:"ReplicationConfiguration" json:"-"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "ReplicationConfiguration")]
pub struct Config {
    #[serde(rename = "Rule", alias = "Rules", default)]
    pub Rules: Vec<Rule>,
    /// RoleArn is being reused for s3.lite replication ARN
    #[serde(rename = "Role", default)]
    pub RoleArn: String,
}

// Maximum 2MiB size per replication config.
pub const maxReplicationConfigSize: u64 = 2 << 20;

/// ParseConfig parses ReplicationConfiguration from xml
pub fn ParseConfig(reader: &mut dyn std::io::Read) -> Result<Config> {
    let mut buf = String::new();
    reader.take(maxReplicationConfigSize).read_to_string(&mut buf)?;
    let mut config: Config = quick_xml::de::from_str(&buf)?;
    // By default, set replica modification to enabled if unset.
    for i in 0..config.Rules.len() {
        if config.Rules[i]
            .SourceSelectionCriteria
            .ReplicaModifications
            .Status
            .len()
            == 0
        {
            config.Rules[i].SourceSelectionCriteria = SourceSelectionCriteria {
                ReplicaModifications: ReplicaModifications {
                    Status: Enabled.to_string(),
                },
            };
        }
        // Default DeleteReplication to disabled if unset.
        if config.Rules[i].DeleteReplication.Status.len() == 0 {
            config.Rules[i].DeleteReplication = DeleteReplication {
                Status: Disabled.to_string(),
            };
        }
    }
    Ok(config)
}

impl Config {
    /// Validate - validates the replication configuration
    pub fn Validate(&self, bucket: &str, sameTarget: bool) -> Result<()> {
        let c = self;
        // replication config can't have more than 1000 rules
        if c.Rules.len() > 1000 {
            return Err(errClone(&errReplicationTooManyRules));
        }
        // replication config should have at least one rule
        if c.Rules.len() == 0 {
            return Err(errClone(&errReplicationNoRule));
        }

        // Validate all the rules in the replication config
        let (targetMap, legacyArn) = c.validate_rules(bucket, sameTarget)?;
        // disallow combining old replication configuration which used RoleArn as target ARN with multiple
        // destination replication
        if c.RoleArn != "" && targetMap.len() > 1 {
            return Err(errClone(&errRoleArnPresentForMultipleTargets));
        }
        // validate RoleArn if destination used legacy ARN format.
        if c.RoleArn == "" && legacyArn {
            return Err(errClone(&errRoleArnMissingLegacy));
        }
        Ok(())
    }

    /// validate_rules - validates every rule; returns the distinct destination buckets and whether any
    /// destination uses the legacy ARN format.
    fn validate_rules(&self, bucket: &str, sameTarget: bool) -> Result<(HashSet<String>, bool)> {
        let c = self;
        let mut targetMap: HashSet<String> = HashSet::new();
        let mut priorityMap: HashSet<String> = HashSet::new();
        let mut legacyArn = false;
        for r in c.Rules.iter() {
            targetMap.insert(r.Destination.Bucket.clone());
            r.Validate(bucket, sameTarget)?;
            if !priorityMap.insert(r.Priority.to_string()) {
                return Err(errClone(&errReplicationUniquePriority));
            }
            if r.Destination.LegacyArn() {
                legacyArn = true;
            }
            if c.RoleArn == "" && !r.Destination.TargetArn() {
                return Err(errClone(&errDestinationArnMissing));
            }
        }
        Ok((targetMap, legacyArn))
    }
}

// Types of replication
pub const UnsetReplicationType: Type = Type(0);
pub const ObjectReplicationType: Type = Type(1);
pub const DeleteReplicationType: Type = Type(2);
pub const MetadataReplicationType: Type = Type(3);
pub const HealReplicationType: Type = Type(4);
pub const ExistingObjectReplicationType: Type = Type(5);
pub const ResyncReplicationType: Type = Type(6);
pub const AllReplicationType: Type = Type(7);

impl Type {
    /// Valid returns true if replication type is set
    pub fn Valid(&self) -> bool {
        self.0 > 0
    }

    /// IsDataReplication returns true if content being replicated
    pub fn IsDataReplication(&self) -> bool {
        let t = *self;
        if t == ObjectReplicationType || t == HealReplicationType || t == ExistingObjectReplicationType {
            return true;
        }
        false
    }
}

/// ObjectOpts provides information to deduce whether replication
/// can be triggered on the resultant object.
#[derive(Debug, Clone, Default)]
pub struct ObjectOpts {
    pub Name: String,
    pub UserTags: String,
    pub VersionID: String,
    pub DeleteMarker: bool,
    pub SSEC: bool,
    pub OpType: Type,
    pub Replica: bool,
    pub ExistingObject: bool,
    pub TargetArn: String,
}

impl Config {
    /// HasExistingObjectReplication returns true if any of the rule returns 'ExistingObjects' replication.
    pub fn HasExistingObjectReplication(&self, arn: &str) -> (bool, bool) {
        let c = self;
        let mut hasARN = false;
        for rule in c.Rules.iter() {
            if rule.Destination.ARN != arn && c.RoleArn != arn {
                continue;
            }
            hasARN = true;
            if rule.ExistingObjectReplication.Status == Enabled {
                return (true, true);
            }
        }
        (hasARN, false)
    }

    /// FilterActionableRules returns the rules actions that need to be executed
    /// after evaluating prefix/tag filtering
    pub fn FilterActionableRules(&self, obj: &ObjectOpts) -> Vec<Rule> {
        let c = self;
        if obj.Name == "" && (obj.OpType != ResyncReplicationType && obj.OpType != AllReplicationType) {
            return Vec::new();
        }
        let mut rules: Vec<Rule> = c
            .Rules
            .iter()
            .filter(|rule| c.rule_matches_obj(rule, obj))
            .cloned()
            .collect();
        sort_rules_by_priority(&mut rules);
        rules
    }

    /// rule_matches_obj - whether the rule is actionable for the object after prefix/tag filtering.
    fn rule_matches_obj(&self, rule: &Rule, obj: &ObjectOpts) -> bool {
        if rule.Status == Disabled {
            return false;
        }
        if obj.TargetArn != "" && rule.Destination.ARN != obj.TargetArn && self.RoleArn != obj.TargetArn {
            return false;
        }
        // Ignore other object level and prefix filters for resyncing target/listing bucket targets
        if obj.OpType == ResyncReplicationType || obj.OpType == AllReplicationType {
            return true;
        }
        if obj.ExistingObject && rule.ExistingObjectReplication.Status == Disabled {
            return false;
        }
        if !obj.Name.starts_with(&rule.Prefix()) {
            return false;
        }
        // Filter.TestTags has a pointer receiver (caches tags): work on a copy
        let mut filter = rule.Filter.clone();
        filter.TestTags(&obj.UserTags)
    }

    /// GetDestination returns destination bucket and storage class.
    pub fn GetDestination(&self) -> Destination {
        if self.Rules.len() > 0 {
            return self.Rules[0].Destination.clone();
        }
        Destination::default()
    }

    /// Replicate returns true if the object should be replicated.
    pub fn Replicate(&self, obj: &ObjectOpts) -> bool {
        let c = self;
        let rules = c.FilterActionableRules(obj);
        // The first enabled rule decides.
        let Some(rule) = rules.iter().find(|rule| rule.Status != Disabled) else {
            return false;
        };
        if obj.ExistingObject && rule.ExistingObjectReplication.Status == Disabled {
            return false;
        }
        if obj.OpType == DeleteReplicationType {
            if obj.VersionID != "" {
                // check s3.lite extension for versioned deletes
                return rule.DeleteReplication.Status == Enabled;
            }
            return rule.DeleteMarkerReplication.Status == Enabled;
        }
        // regular object/metadata replication
        rule.MetadataReplicate(obj)
    }

    /// HasActiveRules - returns whether replication policy has active rules
    /// Optionally a prefix can be supplied.
    /// If recursive is specified the function will also return true if any level below the
    /// prefix has active rules. If no prefix is specified recursive is effectively true.
    pub fn HasActiveRules(&self, prefix: &str, recursive: bool) -> bool {
        let c = self;
        if c.Rules.len() == 0 {
            return false;
        }
        c.Rules.iter().any(|rule| rule_is_active(rule, prefix, recursive))
    }

    /// FilterTargetArns returns a slice of distinct target arns in the config
    pub fn FilterTargetArns(&self, obj: &ObjectOpts) -> Vec<String> {
        let c = self;
        let mut arns: Vec<String> = Vec::new();

        let mut tgtsMap: HashSet<String> = HashSet::new();
        let rules = c.FilterActionableRules(obj);
        for rule in rules.iter() {
            if rule.Status == Disabled {
                continue;
            }
            if c.RoleArn != "" {
                arns.push(c.RoleArn.clone()); // use legacy RoleArn if present
                return arns;
            }
            if !tgtsMap.contains(&rule.Destination.ARN) {
                tgtsMap.insert(rule.Destination.ARN.clone());
            }
        }
        for k in tgtsMap.iter() {
            arns.push(k.clone());
        }
        arns
    }
}

/// rule_is_active - the rule is enabled and its prefix is compatible with the tested `prefix`.
fn rule_is_active(rule: &Rule, prefix: &str, recursive: bool) -> bool {
    if rule.Status == Disabled {
        return false;
    }
    if prefix.len() > 0 && rule.Filter.Prefix.len() > 0 {
        // incoming prefix must be in rule prefix
        if !recursive && !prefix.starts_with(&rule.Filter.Prefix) {
            return false;
        }
        // If recursive, we can skip this rule if it doesn't match the tested prefix or level below prefix
        // does not match
        if recursive && !rule.Prefix().starts_with(prefix) && !prefix.starts_with(&rule.Prefix()) {
            return false;
        }
    }
    true
}

/// sort_rules_by_priority - sort.Slice(rules, less): the Go comparator is not a strict weak order, so use
/// a stable insertion sort driven by the same less() instead of sort_by (may panic).
fn sort_rules_by_priority(rules: &mut Vec<Rule>) {
    let less = |a: &Rule, b: &Rule| a.Priority > b.Priority && a.Destination.String() == b.Destination.String();
    for i in 1..rules.len() {
        let mut j = i;
        while j > 0 && less(&rules[j], &rules[j - 1]) {
            rules.swap(j, j - 1);
            j -= 1;
        }
    }
}
