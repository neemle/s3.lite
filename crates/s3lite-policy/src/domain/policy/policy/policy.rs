use crate::domain::policy::policy::Decision::*;
use anyhow::anyhow;
use crate::domain::policy::constants_gen::default_policies;
use crate::domain::policy::decode::{DocumentDecoder, policy_from_json, policy_from_node};
use crate::domain::policy::gojson::{Dec, Node, decode_first, unmarshal_node};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{ALLOW, Action, DENY, ID, errorf};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use crate::domain::kernel::set;
use std::io::Read;
use crate::domain::policy::policy::constants::DEFAULT_VERSION;
use crate::domain::policy::policy::args::Args;
use crate::domain::policy::policy::policies_parse::merge_all_policies;
use crate::domain::policy::policy::decision::Decision;

/// Policy - iam bucket iamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    pub id: ID,
    pub version: String,
    pub statements: Vec<Statement>,
}

impl Policy {
/// MatchResource matches resource with match resource patterns
    pub fn match_resource(&self, resource: &str) -> bool {
        self.statements.iter().any(|statement| statement.resources.match_resource(resource))
    }

/// Decide - decides whether the given args is allowed or not. If no policy statement explicitly allows or
    /// denies the operation in the Args, it returns `NoDecision`. It is upto the caller to handle such cases.
    pub fn decide(&self, args: &Args) -> Decision {
        // Check all deny statements. If any one statement denies, return false.
        for statement in self.statements.iter() {
            if statement.effect == DENY && !statement.is_allowed(args) {
                return DenyDecision;
            }
        }
        // Applied any 'Deny' only policies, if we have reached here it means that there were no 'Deny' policies.
        if args.deny_only {
            return AllowDecision;
        }
        // For owner, its allowed by default.
        if args.is_owner {
            return AllowDecision;
        }
        // Check all allow statements. If any one statement allows, return true.
        for statement in self.statements.iter() {
            if statement.effect == ALLOW && statement.is_allowed(args) {
                return AllowDecision;
            }
        }
        NoDecision
    }

/// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn is_allowed(&self, args: &Args) -> bool {
        self.decide(args) == AllowDecision
    }

/// IsEmpty - returns whether policy is empty or not.
    pub fn is_blank(&self) -> bool {
        self.statements.is_empty()
    }

/// isValid - checks if Policy is valid or not.
    pub fn is_valid(&self) -> Result<()> {
        if self.version != DEFAULT_VERSION && self.version != "" {
            return Err(perr!("invalid version '{}'", self.version));
        }
        for statement in self.statements.iter() {
            statement.is_valid()?;
        }
        Ok(())
    }

/// Validate - validates all statements are for given bucket or not.
    pub fn ensure_valid(&self) -> Result<()> {
        self.is_valid()
    }

/// ValidateStrict applies strict validation rules suitable for new policy creation. It rejects policies that
    /// would be accepted by Validate for backward compatibility but are invalid going forward.
    pub fn validate_strict(&self) -> Result<()> {
        if self.version != DEFAULT_VERSION && self.version != "" {
            return Err(perr!("invalid version '{}'", self.version));
        }
        for statement in self.statements.iter() {
            statement.is_valid_strict()?;
        }
        Ok(())
    }

/// dropDuplicateStatements removes duplicate statements (the first of equal statements is kept).
    pub fn remove_duplicate_statements(&mut self) {
        let mut kept: Vec<Statement> = Vec::with_capacity(self.statements.len());
        for state in self.statements.drain(..) {
            if !kept.iter().any(|k| k.equals(&state)) {
                kept.push(state);
            }
        }
        self.statements = kept;
    }

/// Equals returns true if the two policies are identical
    pub fn equals(&self, other: &Policy) -> bool {
        if self.id != other.id || self.version != other.version || self.statements.len() != other.statements.len() {
            return false;
        }
        self.statements.iter().zip(other.statements.iter()).all(|(ours, theirs)| theirs.equals(ours))
    }

/// Merge merges two policies documents and drop duplicate statements if any.
    pub fn merge(&self, input: &Policy) -> Policy {
        merge_all_policies([self.clone(), input.clone()])
    }

/// MarshalJSON - encodes the policy like Go's json.Marshal(Policy).
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        self.marshal(&mut out).map_err(|error| anyhow!("{}", error))?;
        Ok(out.into_bytes())
    }

/// UnmarshalJSON - decodes JSON data into a policy (no validation): json.Unmarshal into a Policy.
    pub fn unmarshal_json(data: &[u8]) -> Result<Policy> {
        policy_from_json(data).map_err(|error| perr!("{}", error))
    }
}
