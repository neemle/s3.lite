//! PORT OF go-src/internal/bucket/replication/replication.go (294 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;

/// Config - replication configuration specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
// XMLName `xml:"ReplicationConfiguration" json:"-"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "ReplicationConfiguration")]
pub struct Config {
    #[serde(rename = "Rule", alias = "Rules", default)]
    pub rules: Vec<Rule>,
    /// RoleArn is being reused for s3.lite replication ARN
    #[serde(rename = "Role", default)]
    pub role_arn: String,
}

// Maximum 2MiB size per replication config.
pub(crate) const MAX_REPLICATION_CONFIG_SIZE: u64 = 2 << 20;

/// ParseConfig parses ReplicationConfiguration from xml
pub fn parse_config(reader: &mut dyn std::io::Read) -> Result<Config> {
    let mut buffer = String::new();
    reader.take(MAX_REPLICATION_CONFIG_SIZE).read_to_string(&mut buffer)?;
    let mut config: Config = quick_xml::de::from_str(&buffer)?;
    // By default, set replica modification to enabled if unset.
    for i in 0..config.rules.len() {
        if config.rules[i]
            .source_selection_criteria
            .replica_modifications
            .status
            .len()
            == 0
        {
            config.rules[i].source_selection_criteria = SourceSelectionCriteria {
                replica_modifications: ReplicaModifications {
                    status: ENABLED.to_string(),
                },
            };
        }
        // Default DeleteReplication to disabled if unset.
        if config.rules[i].delete_replication.status.len() == 0 {
            config.rules[i].delete_replication = DeleteReplication {
                status: DISABLED.to_string(),
            };
        }
    }
    Ok(config)
}

impl Config {
    /// Validate - validates the replication configuration
    pub fn ensure_valid(&self, bucket: &str, same_target: bool) -> Result<()> {
        let config = self;
        // replication config can't have more than 1000 rules
        if config.rules.len() > 1000 {
            return Err(err_clone(&ReplicationConfigError::ReplicationTooManyRules));
        }
        // replication config should have at least one rule
        if config.rules.len() == 0 {
            return Err(err_clone(&ReplicationConfigError::ReplicationNoRule));
        }

        // Validate all the rules in the replication config
        let (target_map, legacy_arn) = config.validate_rules(bucket, same_target)?;
        // disallow combining old replication configuration which used RoleArn as target ARN with multiple
        // destination replication
        if config.role_arn != "" && target_map.len() > 1 {
            return Err(err_clone(&ReplicationConfigError::RoleArnPresentForMultipleTargets));
        }
        // validate RoleArn if destination used legacy ARN format.
        if config.role_arn == "" && legacy_arn {
            return Err(err_clone(&ReplicationConfigError::RoleArnMissingLegacy));
        }
        Ok(())
    }

    /// validate_rules - validates every rule; returns the distinct destination buckets and whether any
    /// destination uses the legacy ARN format.
    fn validate_rules(&self, bucket: &str, same_target: bool) -> Result<(HashSet<String>, bool)> {
        let config = self;
        let mut target_map: HashSet<String> = HashSet::new();
        let mut priority_map: HashSet<String> = HashSet::new();
        let mut legacy_arn = false;
        for rule in config.rules.iter() {
            target_map.insert(rule.destination.bucket.clone());
            rule.ensure_valid(bucket, same_target)?;
            if !priority_map.insert(rule.priority.to_string()) {
                return Err(err_clone(&ReplicationConfigError::ReplicationUniquePriority));
            }
            if rule.destination.legacy_arn() {
                legacy_arn = true;
            }
            if config.role_arn == "" && !rule.destination.target_arn() {
                return Err(err_clone(&ReplicationConfigError::DestinationArnMissing));
            }
        }
        Ok((target_map, legacy_arn))
    }
}

pub const OBJECT_REPLICATION_TYPE: Type = Type(1);
pub const DELETE_REPLICATION_TYPE: Type = Type(2);
pub const METADATA_REPLICATION_TYPE: Type = Type(3);
pub const HEAL_REPLICATION_TYPE: Type = Type(4);
pub const EXISTING_OBJECT_REPLICATION_TYPE: Type = Type(5);
pub const RESYNC_REPLICATION_TYPE: Type = Type(6);
pub const ALL_REPLICATION_TYPE: Type = Type(7);

impl Type {
    /// Valid returns true if replication type is set
    pub fn valid(&self) -> bool {
        self.0 > 0
    }

    /// IsDataReplication returns true if content being replicated
    pub fn is_data_replication(&self) -> bool {
        let replication_type = *self;
        if replication_type == OBJECT_REPLICATION_TYPE || replication_type == HEAL_REPLICATION_TYPE || replication_type == EXISTING_OBJECT_REPLICATION_TYPE {
            return true;
        }
        false
    }
}

/// ObjectOpts provides information to deduce whether replication
/// can be triggered on the resultant object.
#[derive(Debug, Clone, Default)]
pub struct ObjectOpts {
    pub name: String,
    pub user_tags: String,
    pub version_id: String,
    pub delete_marker: bool,
    pub ssec: bool,
    pub op_type: Type,
    pub replica: bool,
    pub existing_object: bool,
    pub target_arn: String,
}

impl Config {
    /// HasExistingObjectReplication returns true if any of the rule returns 'ExistingObjects' replication.
    pub fn has_existing_object_replication(&self, arn: &str) -> (bool, bool) {
        let config = self;
        let mut has_arn = false;
        for rule in config.rules.iter() {
            if rule.destination.arn != arn && config.role_arn != arn {
                continue;
            }
            has_arn = true;
            if rule.existing_object_replication.status == ENABLED {
                return (true, true);
            }
        }
        (has_arn, false)
    }

    /// FilterActionableRules returns the rules actions that need to be executed
    /// after evaluating prefix/tag filtering
    pub fn filter_actionable_rules(&self, object: &ObjectOpts) -> Vec<Rule> {
        let config = self;
        if object.name == "" && (object.op_type != RESYNC_REPLICATION_TYPE && object.op_type != ALL_REPLICATION_TYPE) {
            return Vec::new();
        }
        let mut rules: Vec<Rule> = config
            .rules
            .iter()
            .filter(|rule| config.rule_matches_obj(rule, object))
            .cloned()
            .collect();
        sort_rules_by_priority(&mut rules);
        rules
    }

    /// rule_matches_obj - whether the rule is actionable for the object after prefix/tag filtering.
    fn rule_matches_obj(&self, rule: &Rule, object: &ObjectOpts) -> bool {
        if rule.status == DISABLED {
            return false;
        }
        if object.target_arn != "" && rule.destination.arn != object.target_arn && self.role_arn != object.target_arn {
            return false;
        }
        // Ignore other object level and prefix filters for resyncing target/listing bucket targets
        if object.op_type == RESYNC_REPLICATION_TYPE || object.op_type == ALL_REPLICATION_TYPE {
            return true;
        }
        if object.existing_object && rule.existing_object_replication.status == DISABLED {
            return false;
        }
        if !object.name.starts_with(&rule.prefix()) {
            return false;
        }
        // Filter.TestTags has a pointer receiver (caches tags): work on a copy
        let mut filter = rule.filter.clone();
        filter.test_tags(&object.user_tags)
    }

    /// Replicate returns true if the object should be replicated.
    pub fn replicate(&self, object: &ObjectOpts) -> bool {
        let config = self;
        let rules = config.filter_actionable_rules(object);
        // The first enabled rule decides.
        let Some(rule) = rules.iter().find(|rule| rule.status != DISABLED) else {
            return false;
        };
        if object.existing_object && rule.existing_object_replication.status == DISABLED {
            return false;
        }
        if object.op_type == DELETE_REPLICATION_TYPE {
            // A delete marker, new or named by its version id (the purge that removes it, the heal or resync of a
            // marker that exists), follows the marker switch: the purge undoes the marker the same rule replicated.
            // Only the removal of a data version needs the s3.lite extension for versioned deletes.
            if object.version_id != "" && !object.delete_marker {
                return rule.delete_replication.status == ENABLED;
            }
            return rule.delete_marker_replication.status == ENABLED;
        }
        // regular object/metadata replication
        rule.metadata_replicate(object)
    }

    /// HasActiveRules - returns whether replication policy has active rules
    /// Optionally a prefix can be supplied.
    /// If recursive is specified the function will also return true if any level below the
    /// prefix has active rules. If no prefix is specified recursive is effectively true.
    pub fn has_active_rules(&self, prefix: &str, recursive: bool) -> bool {
        let config = self;
        if config.rules.len() == 0 {
            return false;
        }
        config.rules.iter().any(|rule| rule_is_active(rule, prefix, recursive))
    }

    /// FilterTargetArns returns a slice of distinct target arns in the config
    pub fn filter_target_arns(&self, object: &ObjectOpts) -> Vec<String> {
        let config = self;
        let mut arns: Vec<String> = Vec::new();

        let mut tgts_map: HashSet<String> = HashSet::new();
        let rules = config.filter_actionable_rules(object);
        for rule in rules.iter() {
            if rule.status == DISABLED {
                continue;
            }
            if config.role_arn != "" {
                arns.push(config.role_arn.clone()); // use legacy RoleArn if present
                return arns;
            }
            if !tgts_map.contains(&rule.destination.arn) {
                tgts_map.insert(rule.destination.arn.clone());
            }
        }
        for k in tgts_map.iter() {
            arns.push(k.clone());
        }
        arns
    }
}

/// rule_is_active - the rule is enabled and its prefix is compatible with the tested `prefix`.
fn rule_is_active(rule: &Rule, prefix: &str, recursive: bool) -> bool {
    if rule.status == DISABLED {
        return false;
    }
    if prefix.len() > 0 && rule.filter.prefix.len() > 0 {
        // incoming prefix must be in rule prefix
        if !recursive && !prefix.starts_with(&rule.filter.prefix) {
            return false;
        }
        // If recursive, we can skip this rule if it doesn't match the tested prefix or level below prefix
        // does not match
        if recursive && !rule.prefix().starts_with(prefix) && !prefix.starts_with(&rule.prefix()) {
            return false;
        }
    }
    true
}

/// sort_rules_by_priority - sort.Slice(rules, less): the Go comparator is not a strict weak order, so use
/// a stable insertion sort driven by the same less() instead of sort_by (may panic).
fn sort_rules_by_priority(rules: &mut Vec<Rule>) {
    let less = |left: &Rule, right: &Rule| left.priority > right.priority && left.destination.string() == right.destination.string();
    for i in 1..rules.len() {
        let mut j = i;
        while j > 0 && less(&rules[j], &rules[j - 1]) {
            rules.swap(j, j - 1);
            j -= 1;
        }
    }
}

// Failures of a replication configuration as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum ReplicationConfigError {
    #[error("Replication configuration allows a maximum of 1000 rules")]
    ReplicationTooManyRules,
    #[error("Replication configuration should have at least one rule")]
    ReplicationNoRule,
    #[error("Replication configuration has duplicate priority")]
    ReplicationUniquePriority,
    #[error("Missing required parameter `Role` in ReplicationConfiguration")]
    RoleArnMissingLegacy,
    #[error("Missing required parameter `Destination` in Replication rule")]
    DestinationArnMissing,
    #[error("Invalid ReplicaModification status")]
    InvalidSourceSelectionCriteria,
    #[error("`Role` should be empty in ReplicationConfiguration for multiple targets")]
    RoleArnPresentForMultipleTargets,
}
