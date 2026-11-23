//! ActionSet (actionset.go).
use crate::domain::policy::Action;
use crate::domain::policy::AdminAction;
use crate::domain::policy::action;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::tables::IMPLICIT_ACTIONS;
use crate::domain::policy::types::errorf;
use crate::prelude::Result;
use std::collections::{HashMap, HashSet};
use base64::Engine as _;
use std::fmt::Write as _;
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

/// IntoActionList - variadic helper for `NewActionSet`.
pub trait IntoActionList {
    fn into_action_list(self) -> Vec<Action>;
}
impl IntoActionList for Action {
    fn into_action_list(self) -> Vec<Action> {
        vec![self]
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

    /// Validate checks if all actions are valid
    pub fn ensure_valid(&self) -> Result<()> {
        for action in self.0.iter() {
            if !action.is_valid() {
                return Err(perr!("unsupported action '{}'", action));
            }
        }
        Ok(())
    }

    /// write - the JSON array of the actions.
    pub(super) fn write(&self, out: &mut String) {
        out.push('[');
        for (i, action) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            marshal_string(action.0, out);
        }
        out.push(']');
    }

    /// marshal - MarshalJSON: an empty set is an error.
    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if self.0.is_empty() {
            return Err("empty actions not allowed".to_string());
        }
        self.write(out);
        Ok(())
    }
}
