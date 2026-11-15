//! Policy and Args: evaluation, merging and parsing of IAM policies (policy.go).
use super::*;
use crate::domain::kernel::set;
use std::io::Read;

/// DefaultVersion - default policy version as per AWS S3 specification.
pub const DefaultVersion: &str = "2012-10-17";

/// PolicyName - claim name of the policy name(s) attached to an identity.
pub const PolicyName: &str = "policy";

/// SessionPolicyName - claim name of the (base64 encoded) session policy.
pub const SessionPolicyName: &str = "sessionPolicy";

/// Args - arguments to policy to check whether it is allowed
#[derive(Clone, Debug, Default)]
pub struct Args {
    pub AccountName: String,
    pub Groups: Vec<String>,
    pub Action: Action,
    pub OriginalAction: Action,
    pub BucketName: String,
    pub ConditionValues: HashMap<String, Vec<String>>,
    pub IsOwner: bool,
    pub ObjectName: String,
    pub Claims: HashMap<String, serde_json::Value>,
    /// only applies deny
    pub DenyOnly: bool,
}

// JSON form of Args (Go json tags), sent to OPA / authorization plugins.
impl serde::Serialize for Args {
    fn serialize<S: serde::ser::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = s.serialize_map(Some(10))?;
        m.serialize_entry("account", &self.AccountName)?;
        m.serialize_entry("groups", &self.Groups)?;
        m.serialize_entry("action", &self.Action)?;
        m.serialize_entry("originalAction", &self.OriginalAction)?;
        m.serialize_entry("bucket", &self.BucketName)?;
        m.serialize_entry("conditions", &self.ConditionValues)?;
        m.serialize_entry("owner", &self.IsOwner)?;
        m.serialize_entry("object", &self.ObjectName)?;
        m.serialize_entry("claims", &self.Claims)?;
        m.serialize_entry("denyOnly", &self.DenyOnly)?;
        m.end()
    }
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
fn add_csv(s: &mut set::StringSet, raw: &str) {
    for part in raw.split(',') {
        let part = part.trim();
        if part != "" {
            s.Add(part);
        }
    }
}

/// GetValuesFromClaims returns the list of values for the input claimName. Supports values in following formats:
/// string, comma separated values, string array.
pub fn GetValuesFromClaims<C: ClaimsLookup + ?Sized>(claims: &C, claimName: &str) -> (set::StringSet, bool) {
    let mut s = set::NewStringSet();
    let pname = match claims.lookup_claim(claimName) {
        Some(p) => p,
        None => return (s, false),
    };
    match pname {
        serde_json::Value::Array(arr) => {
            for p in arr.iter() {
                if let serde_json::Value::String(ps) = p {
                    add_csv(&mut s, ps);
                }
            }
            (s, true)
        }
        serde_json::Value::String(v) => {
            add_csv(&mut s, v);
            (s, true)
        }
        _ => (s, false),
    }
}

/// GetPoliciesFromClaims returns the list of policies to be applied for this incoming request, extracting the
/// information from input JWT claims.
pub fn GetPoliciesFromClaims<C: ClaimsLookup + ?Sized>(claims: &C, policyClaimName: &str) -> (set::StringSet, bool) {
    GetValuesFromClaims(claims, policyClaimName)
}

impl Args {
    /// GetPolicies returns the list of policies to be applied for this incoming request, extracting the
    /// information from JWT claims.
    pub fn GetPolicies(&self, policyClaimName: &str) -> (set::StringSet, bool) {
        GetPoliciesFromClaims(&self.Claims, policyClaimName)
    }

    /// GetRoleArn returns the role ARN from JWT claims if present. Otherwise returns empty string.
    pub fn GetRoleArn(&self) -> String {
        match self.Claims.get("roleArn") {
            Some(serde_json::Value::String(s)) => s.clone(),
            _ => String::new(),
        }
    }
}

/// Policy - iam bucket iamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    pub ID: ID,
    pub Version: String,
    pub Statements: Vec<Statement>,
}

/// Decision is an enum type representing the decision made by the policy for the given arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    NoDecision,
    AllowDecision,
    DenyDecision,
}
pub use Decision::*;

/// IsAllowedSerial - checks if the given Args is allowed by any one of the given policies in serial.
pub fn IsAllowedSerial(policies: &[Policy], args: &Args) -> bool {
    let mut gotAllow = false;
    for policy in policies.iter() {
        match policy.Decide(args) {
            DenyDecision => return false,
            AllowDecision => gotAllow = true,
            NoDecision => {}
        }
    }
    gotAllow
}

/// IsAllowedPar - checks if the given Args is allowed by any one of the given policies (the Go version fans out
/// over workers when there are many policies; the decision is the same as the serial one).
pub fn IsAllowedPar(policies: &[Policy], args: &Args) -> bool {
    if policies.is_empty() {
        return false;
    }
    if policies.len() == 1 {
        return policies[0].IsAllowed(args);
    }
    IsAllowedSerial(policies, args)
}

impl Policy {
    /// HasDenyStatement returns if the policy has a deny statement.
    pub fn HasDenyStatement(&self) -> bool {
        self.Statements.iter().any(|s| s.Effect == Deny)
    }

    /// MatchResource matches resource with match resource patterns
    pub fn MatchResource(&self, resource: &str) -> bool {
        self.Statements.iter().any(|s| s.Resources.MatchResource(resource))
    }

    /// IsAllowedActions returns all supported actions for this policy.
    pub fn IsAllowedActions(&self, bucketName: &str, objectName: &str, conditionValues: &HashMap<String, Vec<String>>) -> ActionSet {
        let mut actionSet = ActionSet::default();
        let args = |action: Action, denyOnly: bool| Args {
            BucketName: bucketName.to_string(),
            ObjectName: objectName.to_string(),
            Action: action,
            ConditionValues: conditionValues.clone(),
            DenyOnly: denyOnly,
            ..Default::default()
        };
        for action in SupportedActions() {
            if self.IsAllowed(&args(action, false)) {
                actionSet.Add(action);
            }
        }
        for action in SupportedAdminActions() {
            // Match the server's implicit grants for self-service actions.
            let denyOnly = action == CreateServiceAccountAdminAction || action == ChangeMyPasswordAdminAction;
            let admAction = Action(action.0);
            if self.IsAllowed(&args(admAction, denyOnly)) {
                actionSet.Add(admAction);
            }
        }
        for action in supportedKMSActions() {
            let kmsAction = Action(action.0);
            if self.IsAllowed(&args(kmsAction, false)) {
                actionSet.Add(kmsAction);
            }
        }
        actionSet
    }

    /// Decide - decides whether the given args is allowed or not. If no policy statement explicitly allows or
    /// denies the operation in the Args, it returns `NoDecision`. It is upto the caller to handle such cases.
    pub fn Decide(&self, args: &Args) -> Decision {
        // Check all deny statements. If any one statement denies, return false.
        for statement in self.Statements.iter() {
            if statement.Effect == Deny && !statement.IsAllowedPtr(args) {
                return DenyDecision;
            }
        }
        // Applied any 'Deny' only policies, if we have reached here it means that there were no 'Deny' policies.
        if args.DenyOnly {
            return AllowDecision;
        }
        // For owner, its allowed by default.
        if args.IsOwner {
            return AllowDecision;
        }
        // Check all allow statements. If any one statement allows, return true.
        for statement in self.Statements.iter() {
            if statement.Effect == Allow && statement.IsAllowedPtr(args) {
                return AllowDecision;
            }
        }
        NoDecision
    }

    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn IsAllowed(&self, args: &Args) -> bool {
        self.Decide(args) == AllowDecision
    }

    /// IsEmpty - returns whether policy is empty or not.
    pub fn IsEmpty(&self) -> bool {
        self.Statements.is_empty()
    }

    /// isValid - checks if Policy is valid or not.
    pub fn isValid(&self) -> Result<()> {
        if self.Version != DefaultVersion && self.Version != "" {
            return Err(perr!("invalid version '{}'", self.Version));
        }
        for statement in self.Statements.iter() {
            statement.isValid()?;
        }
        Ok(())
    }

    /// Validate - validates all statements are for given bucket or not.
    pub fn Validate(&self) -> Result<()> {
        self.isValid()
    }

    /// ValidateStrict applies strict validation rules suitable for new policy creation. It rejects policies that
    /// would be accepted by Validate for backward compatibility but are invalid going forward.
    pub fn ValidateStrict(&self) -> Result<()> {
        if self.Version != DefaultVersion && self.Version != "" {
            return Err(perr!("invalid version '{}'", self.Version));
        }
        for statement in self.Statements.iter() {
            statement.isValidStrict()?;
        }
        Ok(())
    }

    /// dropDuplicateStatements removes duplicate statements (the first of equal statements is kept).
    pub fn dropDuplicateStatements(&mut self) {
        let mut kept: Vec<Statement> = Vec::with_capacity(self.Statements.len());
        for st in self.Statements.drain(..) {
            if !kept.iter().any(|k| k.Equals(&st)) {
                kept.push(st);
            }
        }
        self.Statements = kept;
    }

    /// DropDuplicateStatements - dropDuplicateStatements (name of the earlier port).
    pub fn DropDuplicateStatements(&mut self) {
        self.dropDuplicateStatements();
    }

    /// Equals returns true if the two policies are identical
    pub fn Equals(&self, p: &Policy) -> bool {
        if self.ID != p.ID || self.Version != p.Version || self.Statements.len() != p.Statements.len() {
            return false;
        }
        self.Statements.iter().zip(p.Statements.iter()).all(|(a, b)| b.Equals(a))
    }

    /// Merge merges two policies documents and drop duplicate statements if any.
    pub fn Merge(&self, input: &Policy) -> Policy {
        MergePolicies([self.clone(), input.clone()])
    }

    pub fn Clone(&self) -> Policy {
        self.clone()
    }

    /// MarshalJSON - encodes the policy like Go's json.Marshal(Policy).
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        self.marshal(&mut out).map_err(|e| anyhow!("{}", e))?;
        Ok(out.into_bytes())
    }

    /// UnmarshalJSON - decodes JSON data into a policy (no validation): json.Unmarshal into a Policy.
    pub fn UnmarshalJSON(data: &[u8]) -> Result<Policy> {
        policy_from_json(data).map_err(|e| perr!("{}", e))
    }
}

/// MergePolicies merges all the given policies into a single policy dropping any duplicate statements.
pub fn MergePolicies<P: AsRef<[Policy]>>(inputs: P) -> Policy {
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
    for p in inputs.iter() {
        if merged.Version == "" {
            merged.Version = p.Version.clone();
        }
        for st in p.Statements.iter() {
            if !kept.iter().any(|k| k.Equals(st)) {
                kept.push(st.clone());
            }
        }
    }
    merged.Statements = kept;
    merged
}

/// readAll - reads the whole reader.
pub(super) fn readAll<R: Read>(mut reader: R) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).map_err(|e| perr!("{}", e))?;
    Ok(buf)
}

/// ParseConfig - parses data in given reader to Policy.
pub fn ParseConfig<R: Read>(reader: R) -> Result<Policy> {
    let buf = readAll(reader)?;
    let (node, _) = decode_first(&buf).map_err(|e| perr!("{}", e))?;
    let policy = policy_from_node(&node, &buf).map_err(|e| perr!("{}", e))?;
    policy.Validate()?;
    Ok(policy)
}

/// ParseConfigStrict parses and validates with strict rules. Use this when the server is creating or updating
/// policies - it rejects constructs that Validate allows for backward compatibility, as well as non-object JSON
/// values, trailing tokens, and unknown fields that Policy.UnmarshalJSON would otherwise ignore.
pub fn ParseConfigStrict<R: Read>(reader: R) -> Result<Policy> {
    let buf = readAll(reader)?;
    let (node, data) = object_document(&buf, "policy")?;
    let mut dec = Dec::new("subPolicy", true);
    let policy = decode_policy(&mut dec, &node, data);
    let mut policy = dec.finish(policy).map_err(|e| perr!("{}", e.text()))?;
    policy.dropDuplicateStatements();
    policy.ValidateStrict()?;
    Ok(policy)
}

/// object_document - the node of a strict policy document: `buf` (surrounding space trimmed) has to be exactly one
/// JSON object; `what` names the document in the error.
pub(super) fn object_document<'a>(buf: &'a [u8], what: &str) -> Result<(Node, &'a [u8])> {
    let data = trim_space(buf);
    match unmarshal_node(data) {
        Ok(node) if data.first() == Some(&b'{') => Ok((node, data)),
        _ => Err(perr!("{} document must be a JSON object", what)),
    }
}

/// trim_space - bytes.TrimSpace for ASCII spaces (the JSON whitespace set plus the other ASCII spaces).
pub(super) fn trim_space(b: &[u8]) -> &[u8] {
    let is_space = |c: &u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c);
    let start = b.iter().position(|c| !is_space(c)).unwrap_or(b.len());
    let end = b.iter().rposition(|c| !is_space(c)).map_or(start, |i| i + 1);
    &b[start..end]
}

/// DefaultPolicy - canned default policy.
#[derive(Clone, Debug)]
pub struct DefaultPolicy {
    pub Name: String,
    pub Definition: Policy,
}

/// DefaultPolicies - list of canned policies available in s3.lite.
pub static DefaultPolicies: once_cell::sync::Lazy<Vec<DefaultPolicy>> = once_cell::sync::Lazy::new(defaultPolicies);
