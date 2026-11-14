//! Bucket policies: BPStatement, BucketPolicy, BucketPolicyArgs (bucket-policy.go, bucket-policy-statement.go).
use super::*;
use std::io::Read;

/// BucketPolicyArgs - arguments to policy to check whether it is allowed
#[derive(Clone, Debug, Default)]
pub struct BucketPolicyArgs {
    pub AccountName: String,
    pub Groups: Vec<String>,
    pub Action: Action,
    pub BucketName: String,
    pub ConditionValues: HashMap<String, Vec<String>>,
    pub IsOwner: bool,
    pub ObjectName: String,
}

/// BPStatement - bucket policy statement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BPStatement {
    pub SID: ID,
    pub Effect: Effect,
    pub Principal: Principal,
    pub Actions: ActionSet,
    pub NotActions: ActionSet,
    pub Resources: ResourceSet,
    pub NotResources: ResourceSet,
    pub Conditions: condition::Functions,
}

impl BPStatement {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn IsAllowed(&self, args: &BucketPolicyArgs) -> bool {
        self.Effect.IsAllowed(self.check(args))
    }

    fn check(&self, args: &BucketPolicyArgs) -> bool {
        if !self.Principal.Match(&args.AccountName) {
            return false;
        }
        if (!self.Actions.Match(args.Action) && !self.Actions.IsEmpty()) || self.NotActions.Match(args.Action) {
            return false;
        }
        let mut resource = args.BucketName.clone();
        if args.ObjectName != "" {
            if !args.ObjectName.starts_with('/') {
                resource.push('/');
            }
            resource.push_str(&args.ObjectName);
        }
        if !self.Resources.is_empty() && !self.Resources.Match(&resource, &args.ConditionValues) {
            return false;
        }
        if !self.NotResources.is_empty() && self.NotResources.Match(&resource, &args.ConditionValues) {
            return false;
        }
        self.Conditions.Evaluate(&args.ConditionValues)
    }

    fn check_action_resources(&self, action: Action) -> Result<()> {
        let (what_res, what_not, exists): (&str, &str, fn(&ResourceSet) -> bool) = if action.IsObjectAction() {
            ("Resource", "Resource", ResourceSet::ObjectResourceExists)
        } else {
            ("Resource", "Resource", ResourceSet::BucketResourceExists)
        };
        if !self.Resources.is_empty() && !exists(&self.Resources) {
            return Err(perr!("unsupported {} found {} for action {}", what_res, self.Resources.String(), action));
        }
        if !self.NotResources.is_empty() && !exists(&self.NotResources) {
            return Err(perr!("unsupported {} found {} for action {}", what_not, self.NotResources.String(), action));
        }
        Ok(())
    }

    /// isValid - checks whether statement is valid or not.
    pub fn isValid(&self) -> Result<()> {
        if !self.Effect.IsValid() {
            return Err(perr!("invalid Effect {}", self.Effect));
        }
        if !self.Principal.IsValid() {
            return Err(perr!("invalid Principal {}", self.Principal.String()));
        }
        if self.Actions.is_empty() && self.NotActions.is_empty() {
            return Err(perr!("Action must not be empty"));
        }
        if !self.Actions.is_empty() && !self.NotActions.is_empty() {
            return Err(perr!("Action and NotAction cannot be specified in the same statement"));
        }
        if self.Resources.is_empty() && self.NotResources.is_empty() {
            return Err(perr!("Resource must not be empty"));
        }
        if !self.Resources.is_empty() && !self.NotResources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same statement"));
        }
        for action in self.Actions.iter() {
            self.check_action_resources(*action)?;
            let keys = self.Conditions.Keys();
            let keyDiff = keys.Difference(&IAMActionConditionKeyMap.Lookup(*action));
            if !keyDiff.IsEmpty() {
                return Err(perr!("unsupported condition keys '{}' used for action '{}'", keyDiff.String(), action));
            }
        }
        Ok(())
    }

    /// Validate - validates Statement is for given bucket or not.
    pub fn Validate(&self, bucketName: &str) -> Result<()> {
        self.isValid()?;
        if !self.Resources.is_empty() {
            self.Resources.ValidateBucket(bucketName)?;
        }
        if !self.NotResources.is_empty() {
            self.NotResources.ValidateBucket(bucketName)?;
        }
        Ok(())
    }

    /// Equals checks if two statements are equal
    pub fn Equals(&self, st: &BPStatement) -> bool {
        self.Effect == st.Effect
            && self.Principal.Equals(&st.Principal)
            && self.Actions.Equals(&st.Actions)
            && self.NotActions.Equals(&st.NotActions)
            && self.Resources.Equals(&st.Resources)
            && self.NotResources.Equals(&st.NotResources)
            && self.Conditions.Equals(&st.Conditions)
    }

    /// Clone clones Statement structure
    pub fn Clone(&self) -> BPStatement {
        self.clone()
    }
}

/// BucketPolicy - bucket policy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BucketPolicy {
    pub ID: ID,
    pub Version: String,
    pub Statements: Vec<BPStatement>,
}

impl BucketPolicy {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn IsAllowed(&self, args: &BucketPolicyArgs) -> bool {
        // Check all deny statements. If any one statement denies, return false.
        for statement in self.Statements.iter() {
            if statement.Effect == Deny && !statement.IsAllowed(args) {
                return false;
            }
        }
        // For owner, its allowed by default.
        if args.IsOwner {
            return true;
        }
        // Check all allow statements. If any one statement allows, return true.
        self.Statements.iter().any(|s| s.Effect == Allow && s.IsAllowed(args))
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

    /// dropDuplicateStatements removes duplicate statements (the first of equal statements is kept).
    pub fn dropDuplicateStatements(&mut self) {
        let mut kept: Vec<BPStatement> = Vec::with_capacity(self.Statements.len());
        for st in self.Statements.drain(..) {
            if !kept.iter().any(|k| k.Equals(&st)) {
                kept.push(st);
            }
        }
        self.Statements = kept;
    }

    /// Validate - validates all statements are for given bucket or not.
    pub fn Validate(&self, bucketName: &str) -> Result<()> {
        self.isValid()?;
        for statement in self.Statements.iter() {
            statement.Validate(bucketName)?;
        }
        Ok(())
    }

    /// Equals returns true if the two policies are identical
    pub fn Equals(&self, p: &BucketPolicy) -> bool {
        if self.ID != p.ID || self.Version != p.Version || self.Statements.len() != p.Statements.len() {
            return false;
        }
        self.Statements.iter().zip(p.Statements.iter()).all(|(a, b)| b.Equals(a))
    }

    pub fn Clone(&self) -> BucketPolicy {
        self.clone()
    }

    /// MarshalJSON - encodes the bucket policy like Go's json.Marshal(BucketPolicy).
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        self.marshal(&mut out).map_err(|e| anyhow!("{}", e))?;
        Ok(out.into_bytes())
    }

    /// UnmarshalJSON - decodes JSON data into a bucket policy and validates it (without the bucket).
    pub fn UnmarshalJSON(data: &[u8]) -> Result<BucketPolicy> {
        bucket_policy_from_json(data).map_err(|e| perr!("{}", e))
    }
}

/// ParseBucketPolicyConfig - parses data in given reader to Policy.
pub fn ParseBucketPolicyConfig<R: Read>(reader: R, bucketName: &str) -> Result<BucketPolicy> {
    let buf = readAll(reader)?;
    let data: &[u8] = trim_space(&buf);
    if data.is_empty() || data[0] != b'{' || !valid(data) {
        return Err(perr!("bucket policy document must be a JSON object"));
    }
    let (node, _) = decode_first(data).map_err(|e| perr!("{}", e))?;
    let mut dec = Dec::new("subPolicy", true);
    let policy = decode_bucket_policy(&mut dec, &node, data);
    let mut policy = dec.finish(policy).map_err(|e| perr!("{}", e.text()))?;
    policy.isValid().map_err(|e| perr!("{}", e))?;
    policy.dropDuplicateStatements();
    policy.Validate(bucketName)?;
    Ok(policy)
}
