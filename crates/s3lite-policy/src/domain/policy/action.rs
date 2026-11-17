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
pub fn SupportedActions() -> Vec<Action> {
    SUPPORTED_ACTIONS.iter().map(|s| Action(s)).collect()
}

/// SupportedObjectActions - list of all supported object actions.
pub fn SupportedObjectActions() -> Vec<Action> {
    SUPPORTED_OBJECT_ACTIONS.iter().map(|s| Action(s)).collect()
}

/// SupportedAdminActions - list of all supported admin actions.
pub fn SupportedAdminActions() -> Vec<AdminAction> {
    SUPPORTED_ADMIN_ACTIONS.iter().map(|s| AdminAction(s)).collect()
}

/// AdminActionsWithResource - admin actions that operate on a bucket resource.
pub fn AdminActionsWithResource() -> Vec<AdminAction> {
    ADMIN_ACTIONS_WITH_RESOURCE.iter().map(|s| AdminAction(s)).collect()
}

/// supportedKMSActions - list of all supported KMS actions.
pub fn supportedKMSActions() -> Vec<KMSAction> {
    SUPPORTED_KMS_ACTIONS.iter().map(|s| AdminAction(s)).collect()
}

/// supportedSTSActions - list of all supported STS actions.
pub fn supportedSTSActions() -> Vec<Action> {
    SUPPORTED_STS_ACTIONS.iter().map(|s| Action(s)).collect()
}

/// SupportedTableActions - list of all supported S3 Tables actions.
pub fn SupportedTableActions() -> Vec<Action> {
    SUPPORTED_TABLE_ACTIONS.iter().map(|s| Action(s)).collect()
}

/// SupportedVectorsActions - list of all supported S3 Vectors actions.
pub fn SupportedVectorsActions() -> Vec<Action> {
    SUPPORTED_VECTORS_ACTIONS.iter().map(|s| Action(s)).collect()
}

impl Action {
    /// Match - matches action name with action patter.
    pub fn Match(&self, a: Action) -> bool {
        wildcard::Match(self.0, a.0)
    }

    /// IsValid - checks if action is valid or not.
    pub fn IsValid(&self) -> bool {
        SUPPORTED_ACTIONS.iter().any(|sup| wildcard::Match(self.0, sup))
    }

    /// IsObjectAction - returns whether action is object type or not.
    pub fn IsObjectAction(&self) -> bool {
        SUPPORTED_OBJECT_ACTIONS.iter().any(|sup| wildcard::Match(self.0, sup))
    }

    /// isObjectAction - IsObjectAction (name kept for the callers of the earlier port).
    pub fn isObjectAction(&self) -> bool {
        self.IsObjectAction()
    }
}

/// canMatchPrefix - whether a pattern whose literal head is `head` can match text that starts with `prefix`.
fn canMatchPrefix(head: &str, prefix: &str) -> bool {
    if head.len() > prefix.len() {
        return head.starts_with(prefix);
    }
    prefix.starts_with(head)
}

const ADMIN_ACTION_PREFIX: &str = "admin:";

impl AdminAction {
    /// Match - matches action name with action pattern.
    pub fn Match(&self, a: AdminAction) -> bool {
        wildcard::Match(self.0, a.0)
    }

    /// HasResource - reports whether the action (or pattern) covers a bucket-scoped admin action.
    pub fn HasResource(&self) -> bool {
        if ADMIN_WITH_RESOURCE_SET.contains(self.0) {
            return true;
        }
        if !wildcard::Has(self.0) {
            return false;
        }
        ADMIN_ACTIONS_WITH_RESOURCE.iter().any(|a| wildcard::Match(self.0, a))
    }

    /// IsValid - checks if action is valid or not.
    pub fn IsValid(&self) -> bool {
        if SUPPORTED_ADMIN_SET.contains(self.0) {
            return true;
        }
        let star = match self.0.find(['*', '?']) {
            Some(i) => i,
            None => return false,
        };
        if !canMatchPrefix(&self.0[..star], ADMIN_ACTION_PREFIX) {
            return false;
        }
        SUPPORTED_ADMIN_ACTIONS.iter().any(|sup| wildcard::Match(self.0, sup))
    }
}

/// KMSActionIsValid - KMSAction.IsValid (KMSAction is an alias of AdminAction in this port).
pub fn KMSActionIsValid(action: &str) -> bool {
    SUPPORTED_KMS_SET.contains(action)
}

/// STSAction - STS action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct STSAction(pub Action);

impl STSAction {
    /// IsValid - checks if action is valid or not.
    pub fn IsValid(&self) -> bool {
        SUPPORTED_STS_SET.contains((self.0).0)
    }
}

/// TableAction - S3 Tables policy action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct TableAction(pub Action);

impl TableAction {
    /// IsValid - checks if action is valid or not.
    pub fn IsValid(&self) -> bool {
        SUPPORTED_TABLE_SET.contains((self.0).0)
    }
}

/// VectorsAction - S3 Vectors policy action.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct VectorsAction(pub Action);

impl VectorsAction {
    /// IsValid - checks if action is valid or not.
    pub fn IsValid(&self) -> bool {
        SUPPORTED_VECTORS_SET.contains((self.0).0)
    }
}

// ---- condition keys per action -------------------------------------------------------------------------

/// keyset - the CommonKeys plus the given extra key names.
fn keyset(extras: &[&str]) -> condition::KeySet {
    let mut set = condition::KeySet::default();
    for k in condition::CommonKeys.iter() {
        set.Add(k.ToKey());
    }
    for e in extras {
        set.Add(condition::KeyName::from(*e).ToKey());
    }
    set
}

fn all_keys(names: &[condition::KeyName]) -> condition::KeySet {
    condition::NewKeySet(names.iter().map(|k| k.ToKey()))
}

/// ActionConditionKeyMap - holds mapping of supported condition key for an action.
#[derive(Clone, Debug, Default)]
pub struct ActionConditionKeyMap(pub BTreeMap<Action, condition::KeySet>);

impl ActionConditionKeyMap {
    /// Lookup - looks up the action in the condition key map: the common keys plus the keys of every entry
    /// the action (taken as a pattern) matches.
    pub fn Lookup(&self, action: Action) -> condition::KeySet {
        let mut merged = keyset(&[]);
        for (act, ckey) in self.0.iter() {
            if action.Match(*act) {
                merged.Merge(ckey);
            }
        }
        merged
    }
}

/// IAMActionConditionKeyMap - holds mapping of supported condition key for an action.
pub static IAMActionConditionKeyMap: LazyLock<ActionConditionKeyMap> = LazyLock::new(|| {
    let mut m = BTreeMap::new();
    for (act, extras) in IAM_ACTION_CONDITION_KEY_EXTRAS.iter() {
        let set = if *act == AllActions.0 { all_keys(&condition::AllSupportedKeys) } else { keyset(extras) };
        m.insert(Action(act), set);
    }
    ActionConditionKeyMap(m)
});

/// VectorsActionConditionKeyMap - the condition keys of each S3 Vectors action (the common keys).
pub static VectorsActionConditionKeyMap: LazyLock<BTreeMap<Action, condition::KeySet>> = LazyLock::new(|| {
    SUPPORTED_VECTORS_ACTIONS.iter().map(|a| (Action(a), keyset(&[]))).collect()
});

/// tableActionConditionKeyMap - the condition keys of each S3 Tables action.
pub(super) static TABLE_ACTION_CONDITION_KEY_MAP: LazyLock<BTreeMap<Action, condition::KeySet>> = LazyLock::new(|| {
    TABLE_ACTION_CONDITION_KEY_EXTRAS.iter().map(|(a, extras)| (Action(a), keyset(extras))).collect()
});

/// adminActionConditionKeyMap lookup: every supported admin action accepts AllSupportedAdminKeys.
pub fn admin_action_keys(action: &str) -> condition::KeySet {
    if SUPPORTED_ADMIN_SET.contains(action) {
        return all_keys(&condition::AllSupportedAdminKeys);
    }
    condition::KeySet::default()
}

/// stsActionConditionKeyMap lookup: every supported STS action accepts AllSupportedSTSKeys.
pub fn sts_action_keys(action: &str) -> condition::KeySet {
    if SUPPORTED_STS_SET.contains(action) {
        return all_keys(&condition::AllSupportedSTSKeys);
    }
    condition::KeySet::default()
}

/// table_action_keys - tableActionConditionKeyMap[action] (exact action name).
pub fn table_action_keys(action: Action) -> condition::KeySet {
    TABLE_ACTION_CONDITION_KEY_MAP.get(&action).cloned().unwrap_or_default()
}

/// vectors_action_keys - VectorsActionConditionKeyMap[action] (exact action name).
pub fn vectors_action_keys(action: Action) -> condition::KeySet {
    VectorsActionConditionKeyMap.get(&action).cloned().unwrap_or_default()
}

/// isSensitiveBucketMutation - whether the action is one of the bucket configuration writes protected from
/// object-only ("bucket/*") grants.
pub(super) fn isSensitiveBucketMutation(action: Action) -> bool {
    SENSITIVE_BUCKET_MUTATION_ACTIONS.contains(&action.0)
}
