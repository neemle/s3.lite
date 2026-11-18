//! Action, AdminAction, KMSAction, STSAction, TableAction, VectorsAction: validity and matching
//! (action.go, admin-action.go, kms-action.go, sts-action.go, table-action.go, vectors-action.go).
use super::*;
use crate::domain::kernel::wildcard;
use std::sync::LazyLock;

/// set_of - a lookup set of the generated name tables.
fn set_of(names: &'static [&'static str]) -> HashSet<&'static str> {
    names.iter().copied().collect()
}

static SUPPORTED_ADMIN_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(SUPPORTED_ADMIN_ACTIONS));
static ADMIN_WITH_RESOURCE_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(ADMIN_ACTIONS_WITH_RESOURCE));
static SUPPORTED_KMS_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(SUPPORTED_KMS_ACTIONS));
static SUPPORTED_STS_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(SUPPORTED_STS_ACTIONS));
static SUPPORTED_TABLE_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(SUPPORTED_TABLE_ACTIONS));
static SUPPORTED_VECTORS_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| set_of(SUPPORTED_VECTORS_ACTIONS));

/// SupportedActions - list of all supported actions.
pub fn supported_actions() -> Vec<Action> {
    SUPPORTED_ACTIONS.iter().map(|name| Action(name)).collect()
}

/// SupportedObjectActions - list of all supported object actions.
pub fn supported_object_actions() -> Vec<Action> {
    SUPPORTED_OBJECT_ACTIONS.iter().map(|name| Action(name)).collect()
}

/// SupportedAdminActions - list of all supported admin actions.
pub fn supported_admin_actions() -> Vec<AdminAction> {
    SUPPORTED_ADMIN_ACTIONS.iter().map(|name| AdminAction(name)).collect()
}

/// AdminActionsWithResource - admin actions that operate on a bucket resource.
pub fn admin_actions_with_resource() -> Vec<AdminAction> {
    ADMIN_ACTIONS_WITH_RESOURCE.iter().map(|name| AdminAction(name)).collect()
}

/// supportedKMSActions - list of all supported KMS actions.
pub fn supported_kms_actions() -> Vec<KMSAction> {
    SUPPORTED_KMS_ACTIONS.iter().map(|name| AdminAction(name)).collect()
}

/// supportedSTSActions - list of all supported STS actions.
pub fn supported_sts_actions() -> Vec<Action> {
    SUPPORTED_STS_ACTIONS.iter().map(|name| Action(name)).collect()
}

/// SupportedTableActions - list of all supported S3 Tables actions.
pub fn supported_table_actions() -> Vec<Action> {
    SUPPORTED_TABLE_ACTIONS.iter().map(|name| Action(name)).collect()
}

/// SupportedVectorsActions - list of all supported S3 Vectors actions.
pub fn supported_vectors_actions() -> Vec<Action> {
    SUPPORTED_VECTORS_ACTIONS.iter().map(|name| Action(name)).collect()
}

impl Action {
    /// Match - matches action name with action patter.
    pub fn match_(&self, action: Action) -> bool {
        wildcard::match_(self.0, action.0)
    }

    /// IsValid - checks if action is valid or not.
    pub fn is_valid(&self) -> bool {
        SUPPORTED_ACTIONS.iter().any(|sup| wildcard::match_(self.0, sup))
    }

    /// IsObjectAction - returns whether action is object type or not.
    pub fn is_object_action(&self) -> bool {
        SUPPORTED_OBJECT_ACTIONS.iter().any(|sup| wildcard::match_(self.0, sup))
    }

}

/// canMatchPrefix - whether a pattern whose literal head is `head` can match text that starts with `prefix`.
fn can_match_prefix(head: &str, prefix: &str) -> bool {
    if head.len() > prefix.len() {
        return head.starts_with(prefix);
    }
    prefix.starts_with(head)
}

const ADMIN_ACTION_PREFIX: &str = "admin:";

impl AdminAction {
    /// Match - matches action name with action pattern.
    pub fn match_(&self, action: AdminAction) -> bool {
        wildcard::match_(self.0, action.0)
    }

    /// HasResource - reports whether the action (or pattern) covers a bucket-scoped admin action.
    pub fn has_resource(&self) -> bool {
        if ADMIN_WITH_RESOURCE_SET.contains(self.0) {
            return true;
        }
        if !wildcard::has(self.0) {
            return false;
        }
        ADMIN_ACTIONS_WITH_RESOURCE.iter().any(|candidate| wildcard::match_(self.0, candidate))
    }

    /// IsValid - checks if action is valid or not.
    pub fn is_valid(&self) -> bool {
        if SUPPORTED_ADMIN_SET.contains(self.0) {
            return true;
        }
        let Some(star) = self.0.find(['*', '?']) else {
            return false;
        };
        if !can_match_prefix(&self.0[..star], ADMIN_ACTION_PREFIX) {
            return false;
        }
        SUPPORTED_ADMIN_ACTIONS.iter().any(|sup| wildcard::match_(self.0, sup))
    }
}

/// KMSActionIsValid - KMSAction.IsValid (KMSAction is an alias of AdminAction in this port).
pub fn kms_action_is_valid(action: &str) -> bool {
    SUPPORTED_KMS_SET.contains(action)
}

/// STSAction - STS action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct STSAction(pub Action);

impl STSAction {
    /// IsValid - checks if action is valid or not.
    pub fn is_valid(&self) -> bool {
        SUPPORTED_STS_SET.contains((self.0).0)
    }
}

/// TableAction - S3 Tables policy action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct TableAction(pub Action);

impl TableAction {
    /// IsValid - checks if action is valid or not.
    pub fn is_valid(&self) -> bool {
        SUPPORTED_TABLE_SET.contains((self.0).0)
    }
}

/// VectorsAction - S3 Vectors policy action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct VectorsAction(pub Action);

impl VectorsAction {
    /// IsValid - checks if action is valid or not.
    pub fn is_valid(&self) -> bool {
        SUPPORTED_VECTORS_SET.contains((self.0).0)
    }
}

// ---- condition keys per action -------------------------------------------------------------------------

/// keyset - the CommonKeys plus the given extra key names.
fn keyset(extras: &[&str]) -> condition::KeySet {
    let mut set = condition::KeySet::default();
    for k in condition::COMMON_KEYS.iter() {
        set.add_entry(k.to_key());
    }
    for extra in extras {
        set.add_entry(condition::KeyName::from(*extra).to_key());
    }
    set
}

fn all_keys(names: &[condition::KeyName]) -> condition::KeySet {
    condition::new_key_set(names.iter().map(super::condition::KeyName::to_key))
}

/// ActionConditionKeyMap - holds mapping of supported condition key for an action.
#[derive(Clone, Debug, Default)]
pub struct ActionConditionKeyMap(pub BTreeMap<Action, condition::KeySet>);

impl ActionConditionKeyMap {
    /// Lookup - looks up the action in the condition key map: the common keys plus the keys of every entry
    /// the action (taken as a pattern) matches.
    pub fn lookup(&self, action: Action) -> condition::KeySet {
        let mut merged = keyset(&[]);
        for (act, ckey) in self.0.iter() {
            if action.match_(*act) {
                merged.merge(ckey);
            }
        }
        merged
    }
}

/// IAMActionConditionKeyMap - holds mapping of supported condition key for an action.
pub static IAM_ACTION_CONDITION_KEY_MAP: LazyLock<ActionConditionKeyMap> = LazyLock::new(|| {
    let mut keys = BTreeMap::new();
    for (act, extras) in IAM_ACTION_CONDITION_KEY_EXTRAS.iter() {
        let set = if *act == ALL_ACTIONS.0 { all_keys(&condition::ALL_SUPPORTED_KEYS) } else { keyset(extras) };
        keys.insert(Action(act), set);
    }
    ActionConditionKeyMap(keys)
});

/// VectorsActionConditionKeyMap - the condition keys of each S3 Vectors action (the common keys).
pub static VECTORS_ACTION_CONDITION_KEY_MAP: LazyLock<BTreeMap<Action, condition::KeySet>> = LazyLock::new(|| {
    SUPPORTED_VECTORS_ACTIONS.iter().map(|action| (Action(action), keyset(&[]))).collect()
});

/// tableActionConditionKeyMap - the condition keys of each S3 Tables action.
pub(super) static TABLE_ACTION_CONDITION_KEY_MAP: LazyLock<BTreeMap<Action, condition::KeySet>> = LazyLock::new(|| {
    TABLE_ACTION_CONDITION_KEY_EXTRAS.iter().map(|(action, extras)| (Action(action), keyset(extras))).collect()
});

/// adminActionConditionKeyMap lookup: every supported admin action accepts AllSupportedAdminKeys.
pub fn admin_action_keys(action: &str) -> condition::KeySet {
    if SUPPORTED_ADMIN_SET.contains(action) {
        return all_keys(&condition::ALL_SUPPORTED_ADMIN_KEYS);
    }
    condition::KeySet::default()
}

/// stsActionConditionKeyMap lookup: every supported STS action accepts AllSupportedSTSKeys.
pub fn sts_action_keys(action: &str) -> condition::KeySet {
    if SUPPORTED_STS_SET.contains(action) {
        return all_keys(&condition::ALL_SUPPORTED_STS_KEYS);
    }
    condition::KeySet::default()
}

/// table_action_keys - tableActionConditionKeyMap[action] (exact action name).
pub fn table_action_keys(action: Action) -> condition::KeySet {
    TABLE_ACTION_CONDITION_KEY_MAP.get(&action).cloned().unwrap_or_default()
}

/// vectors_action_keys - VectorsActionConditionKeyMap[action] (exact action name).
pub fn vectors_action_keys(action: Action) -> condition::KeySet {
    VECTORS_ACTION_CONDITION_KEY_MAP.get(&action).cloned().unwrap_or_default()
}

/// isSensitiveBucketMutation - whether the action is one of the bucket configuration writes protected from
/// object-only ("bucket/*") grants.
pub(super) fn is_sensitive_bucket_mutation(action: Action) -> bool {
    SENSITIVE_BUCKET_MUTATION_ACTIONS.contains(&action.0)
}
