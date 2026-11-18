//! ActionSet (actionset.go).
use super::*;
use std::sync::LazyLock;
use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};

/// ActionSet - set of actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionSet(pub BTreeSet<Action>);

impl Deref for ActionSet {
    type Target = BTreeSet<Action>;
    fn deref(&self) -> &BTreeSet<Action> {
        &self.0
    }
}
impl DerefMut for ActionSet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Action> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a ActionSet {
    type Item = &'a Action;
    type IntoIter = std::collections::btree_set::Iter<'a, Action>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for ActionSet {
    type Item = Action;
    type IntoIter = std::collections::btree_set::IntoIter<Action>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl FromIterator<Action> for ActionSet {
    fn from_iter<I: IntoIterator<Item = Action>>(iter: I) -> Self {
        ActionSet(iter.into_iter().collect())
    }
}

/// IntoActionList - variadic helper for `NewActionSet`.
pub trait IntoActionList {
    fn into_action_list(self) -> Vec<Action>;
}
impl IntoActionList for Action {
    fn into_action_list(self) -> Vec<Action> {
        vec![self]
    }
}
impl IntoActionList for AdminAction {
    fn into_action_list(self) -> Vec<Action> {
        vec![Action(self.0)]
    }
}
impl IntoActionList for Vec<Action> {
    fn into_action_list(self) -> Vec<Action> {
        self
    }
}
impl IntoActionList for &[Action] {
    fn into_action_list(self) -> Vec<Action> {
        self.to_vec()
    }
}
impl<const N: usize> IntoActionList for [Action; N] {
    fn into_action_list(self) -> Vec<Action> {
        self.into_iter().collect()
    }
}
impl<const N: usize> IntoActionList for [AdminAction; N] {
    fn into_action_list(self) -> Vec<Action> {
        self.into_iter().map(|action| Action(action.0)).collect()
    }
}
impl IntoActionList for Vec<AdminAction> {
    fn into_action_list(self) -> Vec<Action> {
        self.into_iter().map(|action| Action(action.0)).collect()
    }
}
impl IntoActionList for () {
    fn into_action_list(self) -> Vec<Action> {
        Vec::new()
    }
}

/// NewActionSet - creates new action set.
pub fn new_action_set<T: IntoActionList>(actions: T) -> ActionSet {
    ActionSet(actions.into_action_list().into_iter().collect())
}

/// implicitActions - actions an action of a statement allows implicitly.
static IMPLICIT: LazyLock<HashMap<&'static str, HashSet<&'static str>>> = LazyLock::new(|| {
    IMPLICIT_ACTIONS.iter().map(|(k, implied)| (*k, implied.iter().copied().collect())).collect()
});

impl ActionSet {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// IsEmpty - returns if the current action set is empty
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

    /// Clone clones ActionSet structure
    pub fn duplicate(&self) -> ActionSet {
        self.clone()
    }

    /// Add - add action to the set.
    pub fn add_entry(&mut self, action: Action) {
        self.0.insert(action);
    }

    /// Contains - checks given action exists in the action set.
    pub fn includes(&self, action: Action) -> bool {
        self.0.contains(&action)
    }

    /// Match - matches object name with anyone of action pattern in action set.
    pub fn match_(&self, action: Action) -> bool {
        self.0.iter().any(|candidate| {
            candidate.match_(action) || IMPLICIT.get(candidate.0).is_some_and(|implicits| implicits.contains(action.0))
        })
    }

    /// Equals - checks whether given action set is equal to current action set or not.
    pub fn equals(&self, other: &ActionSet) -> bool {
        self.0 == other.0
    }

    /// Intersection - returns actions available in both ActionSet.
    pub fn intersection(&self, other: &ActionSet) -> ActionSet {
        ActionSet(self.0.intersection(&other.0).copied().collect())
    }

    /// String - fmt.Sprintf("%v", sorted actions).
    pub fn string(&self) -> String {
        let names: Vec<&str> = self.0.iter().map(|action| action.0).collect();
        format!("[{}]", names.join(" "))
    }

    /// ToSlice - returns slice of actions from the action set.
    pub fn to_slice(&self) -> Vec<Action> {
        self.0.iter().copied().collect()
    }

    /// ValidateAdmin checks if all actions are valid Admin actions
    pub(crate) fn validate_admin(&self) -> Result<()> {
        for action in self.0.iter() {
            if !AdminAction(action.0).is_valid() {
                return Err(perr!("unsupported admin action '{}'", action));
            }
        }
        Ok(())
    }

    /// ValidateSTS checks if all actions are valid STS actions
    pub(crate) fn validate_sts(&self) -> Result<()> {
        for action in self.0.iter() {
            if !STSAction(*action).is_valid() {
                return Err(perr!("unsupported STS action '{}'", action));
            }
        }
        Ok(())
    }

    /// ValidateKMS checks if all actions are valid KMS actions
    pub fn validate_kms(&self) -> Result<()> {
        for action in self.0.iter() {
            if !kms_action_is_valid(action.0) {
                return Err(perr!("unsupported KMS action '{}'", action));
            }
        }
        Ok(())
    }

    /// ValidateTable checks if all actions are valid Table actions
    pub fn validate_table(&self) -> Result<()> {
        for action in self.0.iter() {
            if !TableAction(*action).is_valid() {
                return Err(perr!("unsupported table action '{}'", action));
            }
        }
        Ok(())
    }

    /// ValidateVectors checks if all actions are valid Vectors actions
    pub fn validate_vectors(&self) -> Result<()> {
        for action in self.0.iter() {
            if !VectorsAction(*action).is_valid() {
                return Err(perr!("unsupported vectors action '{}'", action));
            }
        }
        Ok(())
    }

    /// Validate checks if all actions are valid
    pub fn ensure_valid(&self) -> Result<()> {
        for action in self.0.iter() {
            if !action.is_valid() {
                return Err(perr!("unsupported action '{}'", action));
            }
        }
        Ok(())
    }

    /// marshal - MarshalJSON: an empty set is an error.
    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if self.0.is_empty() {
            return Err("empty actions not allowed".to_string());
        }
        out.push('[');
        for (i, action) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            marshal_string(action.0, out);
        }
        out.push(']');
        Ok(())
    }
}
