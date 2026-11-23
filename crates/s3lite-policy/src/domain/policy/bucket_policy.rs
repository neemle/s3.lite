//! Bucket policies: BPStatement, BucketPolicy, BucketPolicyArgs (bucket-policy.go, bucket-policy-statement.go).
use crate::domain::policy::Action;
use anyhow::anyhow;
use crate::domain::policy::{action, condition, policy, resource, statement};
use crate::domain::policy::action::IAM_ACTION_CONDITION_KEY_MAP;
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::decode::{DocumentDecoder, bucket_policy_from_json};
use crate::domain::policy::gojson::Dec;
use crate::domain::policy::policy::{DEFAULT_VERSION, object_document, read_all};
use crate::domain::policy::principal::Principal;
use crate::domain::policy::resource::ResourceSet;
use crate::domain::policy::types::{ALLOW, DENY, Effect, ID, errorf};
use crate::prelude::Result;
use std::collections::HashMap;
use base64::Engine as _;
use std::fmt::Write as _;
use std::io::Read;

/// BucketPolicyArgs - arguments to policy to check whether it is allowed
#[derive(Clone, Debug, Default)]
pub struct BucketPolicyArgs {
    pub account_name: String,
    pub groups: Vec<String>,
    pub action: Action,
    pub bucket_name: String,
    pub condition_values: HashMap<String, Vec<String>>,
    pub is_owner: bool,
    pub object_name: String,
}

/// BPStatement - bucket policy statement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BPStatement {
    pub sid: ID,
    pub effect: Effect,
    pub principal: Principal,
    pub actions: ActionSet,
    pub not_actions: ActionSet,
    pub resources: ResourceSet,
    pub not_resources: ResourceSet,
    pub conditions: condition::Functions,
}

impl BPStatement {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn is_allowed(&self, args: &BucketPolicyArgs) -> bool {
        self.effect.is_allowed(self.check(args))
    }

    fn check(&self, args: &BucketPolicyArgs) -> bool {
        if !self.principal.match_(&args.account_name) {
            return false;
        }
        if (!self.actions.match_(args.action) && !self.actions.is_blank()) || self.not_actions.match_(args.action) {
            return false;
        }
        let mut resource = args.bucket_name.clone();
        if args.object_name != "" {
            if !args.object_name.starts_with('/') {
                resource.push('/');
            }
            resource.push_str(&args.object_name);
        }
        if !self.resources.is_empty() && !self.resources.match_(&resource, &args.condition_values) {
            return false;
        }
        if !self.not_resources.is_empty() && self.not_resources.match_(&resource, &args.condition_values) {
            return false;
        }
        self.conditions.evaluate(&args.condition_values)
    }

    fn check_action_resources(&self, action: Action) -> Result<()> {
        let exists: fn(&ResourceSet) -> bool =
            if action.is_object_action() { ResourceSet::object_resource_exists } else { ResourceSet::bucket_resource_exists };
        if !self.resources.is_empty() && !exists(&self.resources) {
            return Err(perr!("unsupported Resource found {} for action {}", self.resources.string(), action));
        }
        if !self.not_resources.is_empty() && !exists(&self.not_resources) {
            return Err(perr!("unsupported Resource found {} for action {}", self.not_resources.string(), action));
        }
        Ok(())
    }

    /// isValid - checks whether statement is valid or not.
    pub fn is_valid(&self) -> Result<()> {
        if !self.effect.is_valid() {
            return Err(perr!("invalid Effect {}", self.effect));
        }
        if !self.principal.is_valid() {
            return Err(perr!("invalid Principal {}", self.principal.string()));
        }
        if self.actions.is_empty() && self.not_actions.is_empty() {
            return Err(perr!("Action must not be empty"));
        }
        if !self.actions.is_empty() && !self.not_actions.is_empty() {
            return Err(perr!("Action and NotAction cannot be specified in the same statement"));
        }
        if self.resources.is_empty() && self.not_resources.is_empty() {
            return Err(perr!("Resource must not be empty"));
        }
        if !self.resources.is_empty() && !self.not_resources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same statement"));
        }
        for action in self.actions.iter() {
            self.check_action_resources(*action)?;
            let keys = self.conditions.key_list();
            let key_diff = keys.difference(&IAM_ACTION_CONDITION_KEY_MAP.lookup(*action));
            if !key_diff.is_blank() {
                return Err(perr!("unsupported condition keys '{}' used for action '{}'", key_diff.string(), action));
            }
        }
        Ok(())
    }

    /// validate_bucket - validates that the resources of the statement are for the given bucket.
    fn validate_bucket(&self, bucket_name: &str) -> Result<()> {
        self.resources.validate_bucket(bucket_name)?;
        self.not_resources.validate_bucket(bucket_name)
    }

    /// Equals checks if two statements are equal
    pub fn equals(&self, state: &BPStatement) -> bool {
        self.effect == state.effect
            && self.principal.equals(&state.principal)
            && self.actions.equals(&state.actions)
            && self.not_actions.equals(&state.not_actions)
            && self.resources.equals(&state.resources)
            && self.not_resources.equals(&state.not_resources)
            && self.conditions.equals(&state.conditions)
    }
}

/// BucketPolicy - bucket policy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BucketPolicy {
    pub id: ID,
    pub version: String,
    pub statements: Vec<BPStatement>,
}

impl BucketPolicy {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn is_allowed(&self, args: &BucketPolicyArgs) -> bool {
        // Check all deny statements. If any one statement denies, return false.
        for statement in self.statements.iter() {
            if statement.effect == DENY && !statement.is_allowed(args) {
                return false;
            }
        }
        // For owner, its allowed by default.
        if args.is_owner {
            return true;
        }
        // Check all allow statements. If any one statement allows, return true.
        self.statements.iter().any(|candidate| candidate.effect == ALLOW && candidate.is_allowed(args))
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

    /// dropDuplicateStatements removes duplicate statements (the first of equal statements is kept).
    pub fn remove_duplicate_statements(&mut self) {
        let mut kept: Vec<BPStatement> = Vec::with_capacity(self.statements.len());
        for state in self.statements.drain(..) {
            if !kept.iter().any(|k| k.equals(&state)) {
                kept.push(state);
            }
        }
        self.statements = kept;
    }

    /// Validate - validates all statements are for given bucket or not.
    pub fn ensure_valid(&self, bucket_name: &str) -> Result<()> {
        self.is_valid()?;
        for statement in self.statements.iter() {
            statement.validate_bucket(bucket_name)?;
        }
        Ok(())
    }

    /// Equals returns true if the two policies are identical
    pub fn equals(&self, other: &BucketPolicy) -> bool {
        if self.id != other.id || self.version != other.version || self.statements.len() != other.statements.len() {
            return false;
        }
        self.statements.iter().zip(other.statements.iter()).all(|(ours, theirs)| theirs.equals(ours))
    }

    /// MarshalJSON - encodes the bucket policy like Go's json.Marshal(BucketPolicy).
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        self.marshal(&mut out).map_err(|error| anyhow!("{}", error))?;
        Ok(out.into_bytes())
    }

    /// UnmarshalJSON - decodes JSON data into a bucket policy and validates it (without the bucket).
    pub fn unmarshal_json(data: &[u8]) -> Result<BucketPolicy> {
        bucket_policy_from_json(data).map_err(|error| perr!("{}", error))
    }
}

/// ParseBucketPolicyConfig - parses data in given reader to Policy.
pub fn parse_bucket_policy_config<R: Read>(mut reader: R, bucket_name: &str) -> Result<BucketPolicy> {
    parse_bucket_policy_reader(&mut reader, bucket_name)
}

/// parse_bucket_policy_reader - ParseBucketPolicyConfig without the generic reader type.
fn parse_bucket_policy_reader(reader: &mut dyn Read, bucket_name: &str) -> Result<BucketPolicy> {
    let buffer = read_all(reader)?;
    let (node, data) = object_document(&buffer, "bucket policy")?;
    let mut errors = Dec::new("subPolicy", true);
    let policy = DocumentDecoder::new(&mut errors, data).bucket_policy(&node);
    let mut policy = errors.finish(policy).map_err(|error| perr!("{}", error.text()))?;
    policy.is_valid().map_err(|error| perr!("{}", error))?;
    policy.remove_duplicate_statements();
    policy.ensure_valid(bucket_name)?;
    Ok(policy)
}
