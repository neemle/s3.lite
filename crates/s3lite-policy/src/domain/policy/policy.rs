//! Policy and Args: evaluation, merging and parsing of IAM policies (policy.go).
use crate::domain::policy::Action;
use anyhow::anyhow;
use crate::domain::policy::{policy, resource, statement};
use crate::domain::policy::constants_gen::default_policies;
use crate::domain::policy::decode::{DocumentDecoder, policy_from_json, policy_from_node};
use crate::domain::policy::gojson::{Dec, Node, decode_first, unmarshal_node};
use crate::domain::policy::policy::Decision::{AllowDecision, DenyDecision, NoDecision};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{ALLOW, DENY, ID, errorf};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use base64::Engine as _;
use std::fmt::Write as _;
use crate::domain::kernel::set;
use std::io::Read;

/// DefaultVersion - default policy version as per AWS S3 specification.
pub const DEFAULT_VERSION: &str = "2012-10-17";

/// PolicyName - claim name of the policy name(s) attached to an identity.
pub const POLICY_NAME: &str = "policy";

/// SessionPolicyName - claim name of the (base64 encoded) session policy.
pub const SESSION_POLICY_NAME: &str = "sessionPolicy";

/// Args - arguments to policy to check whether it is allowed. The JSON form (Go json tags) is what is sent to OPA and
/// authorization plugins.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Args {
    #[serde(rename = "account")]
    pub account_name: String,
    pub groups: Vec<String>,
    pub action: Action,
    #[serde(rename = "originalAction")]
    pub original_action: Action,
    #[serde(rename = "bucket")]
    pub bucket_name: String,
    #[serde(rename = "conditions")]
    pub condition_values: HashMap<String, Vec<String>>,
    #[serde(rename = "owner")]
    pub is_owner: bool,
    #[serde(rename = "object")]
    pub object_name: String,
    pub claims: HashMap<String, serde_json::Value>,
    /// only applies deny
    #[serde(rename = "denyOnly")]
    pub deny_only: bool,
}

/// ClaimsLookup - read access to a claims map (HashMap or serde_json::Map).
pub trait ClaimsLookup {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value>;
}
impl ClaimsLookup for HashMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}
impl ClaimsLookup for BTreeMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}
impl ClaimsLookup for serde_json::Map<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}

/// add_csv - adds the comma separated, trimmed, non-empty parts of raw (empty strings are ignored, considerate
/// towards some user errors).
fn add_csv(string_set: &mut set::StringSet, raw: &str) {
    for part in raw.split(',') {
        let part = part.trim();
        if part != "" {
            string_set.add_entry(part);
        }
    }
}

/// GetValuesFromClaims returns the list of values for the input claimName. Supports values in following formats:
/// string, comma separated values, string array.
pub fn get_values_from_claims<C: ClaimsLookup + ?Sized>(claims: &C, claim_name: &str) -> (set::StringSet, bool) {
    let mut string_set = set::new_string_set();
    let Some(pname) = claims.lookup_claim(claim_name) else {
        return (string_set, false);
    };
    match pname {
        serde_json::Value::Array(arr) => {
            for entry in arr.iter() {
                if let serde_json::Value::String(ps) = entry {
                    add_csv(&mut string_set, ps);
                }
            }
            (string_set, true)
        }
        serde_json::Value::String(text) => {
            add_csv(&mut string_set, text);
            (string_set, true)
        }
        _ => (string_set, false),
    }
}

/// GetPoliciesFromClaims returns the list of policies to be applied for this incoming request, extracting the
/// information from input JWT claims.
pub fn get_policies_from_claims<C: ClaimsLookup + ?Sized>(claims: &C, policy_claim_name: &str) -> (set::StringSet, bool) {
    get_values_from_claims(claims, policy_claim_name)
}

impl Args {
    /// GetPolicies returns the list of policies to be applied for this incoming request, extracting the
    /// information from JWT claims.
    pub fn get_policies(&self, policy_claim_name: &str) -> (set::StringSet, bool) {
        get_policies_from_claims(&self.claims, policy_claim_name)
    }

    /// GetRoleArn returns the role ARN from JWT claims if present. Otherwise returns empty string.
    pub fn get_role_arn(&self) -> String {
        match self.claims.get("roleArn") {
            Some(serde_json::Value::String(text)) => text.clone(),
            _ => String::new(),
        }
    }
}

/// Policy - iam bucket iamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    pub id: ID,
    pub version: String,
    pub statements: Vec<Statement>,
}

/// Decision is an enum type representing the decision made by the policy for the given arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    NoDecision,
    AllowDecision,
    DenyDecision,
}
pub use Decision::*;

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

/// MergePolicies merges all the given policies into a single policy dropping any duplicate statements.
pub fn merge_all_policies<P: AsRef<[Policy]>>(inputs: P) -> Policy {
    merge_policies(inputs.as_ref())
}

/// merge_policies - MergePolicies on a slice (one instantiation of the logic for every input type).
fn merge_policies(inputs: &[Policy]) -> Policy {
    if inputs.is_empty() {
        return Policy::default();
    }
    if inputs.len() == 1 {
        return inputs[0].clone();
    }
    let mut merged = Policy::default();
    let mut kept: Vec<Statement> = Vec::new();
    for input in inputs.iter() {
        if merged.version == "" {
            merged.version = input.version.clone();
        }
        for state in input.statements.iter() {
            if !kept.iter().any(|k| k.equals(state)) {
                kept.push(state.clone());
            }
        }
    }
    merged.statements = kept;
    merged
}

/// readAll - reads the whole reader.
pub(super) fn read_all(reader: &mut dyn Read) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    reader.read_to_end(&mut buffer).map_err(|error| perr!("{}", error))?;
    Ok(buffer)
}

/// ParseConfig - parses data in given reader to Policy.
pub fn parse_config<R: Read>(mut reader: R) -> Result<Policy> {
    parse_policy_reader(&mut reader)
}

/// parse_policy_reader - ParseConfig without the generic reader type.
fn parse_policy_reader(reader: &mut dyn Read) -> Result<Policy> {
    let buffer = read_all(reader)?;
    let (node, _) = decode_first(&buffer).map_err(|error| perr!("{}", error))?;
    let policy = policy_from_node(&node, &buffer).map_err(|error| perr!("{}", error))?;
    policy.ensure_valid()?;
    Ok(policy)
}

/// ParseConfigStrict parses and validates with strict rules. Use this when the server is creating or updating
/// policies - it rejects constructs that Validate allows for backward compatibility, as well as non-object JSON
/// values, trailing tokens, and unknown fields that Policy.UnmarshalJSON would otherwise ignore.
pub fn parse_config_strict<R: Read>(mut reader: R) -> Result<Policy> {
    parse_strict_policy_reader(&mut reader)
}

/// parse_strict_policy_reader - ParseConfigStrict without the generic reader type.
fn parse_strict_policy_reader(reader: &mut dyn Read) -> Result<Policy> {
    let buffer = read_all(reader)?;
    let (node, data) = object_document(&buffer, "policy")?;
    let mut errors = Dec::new("subPolicy", true);
    let policy = DocumentDecoder::new(&mut errors, data).policy(&node);
    let mut policy = errors.finish(policy).map_err(|error| perr!("{}", error.text()))?;
    policy.remove_duplicate_statements();
    policy.validate_strict()?;
    Ok(policy)
}

/// object_document - the node of a strict policy document: `buf` (surrounding space trimmed) has to be exactly one
/// JSON object; `what` names the document in the error.
pub(super) fn object_document<'a>(buffer: &'a [u8], what: &str) -> Result<(Node, &'a [u8])> {
    let data = trim_space(buffer);
    match unmarshal_node(data) {
        Ok(node) if data.first() == Some(&b'{') => Ok((node, data)),
        _ => Err(perr!("{} document must be a JSON object", what)),
    }
}

/// trim_space - bytes.TrimSpace for ASCII spaces (the JSON whitespace set plus the other ASCII spaces).
pub(super) fn trim_space(bytes: &[u8]) -> &[u8] {
    let is_space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c);
    let start = bytes.iter().position(|byte| !is_space(byte)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|byte| !is_space(byte)).map_or(start, |i| i + 1);
    &bytes[start..end]
}

/// DefaultPolicy - canned default policy.
#[derive(Clone, Debug)]
pub struct DefaultPolicy {
    pub name: String,
    pub definition: Policy,
}

/// DefaultPolicies - list of canned policies available in s3.lite.
pub static DEFAULT_POLICIES: std::sync::LazyLock<Vec<DefaultPolicy>> = std::sync::LazyLock::new(default_policies);
