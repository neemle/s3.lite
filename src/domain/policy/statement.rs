//! Statement: evaluation and validation of one IAM policy statement (statement.go).
use super::*;
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicBool, Ordering};

/// Statement - iam policy statement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statement {
    pub SID: ID,
    pub Effect: Effect,
    pub Actions: ActionSet,
    pub NotActions: ActionSet,
    pub Resources: ResourceSet,
    pub NotResources: ResourceSet,
    pub Conditions: condition::Functions,
}

/// legacyBucketResourceMatch, when true, restores the historical behavior in which a bucket-level request (empty
/// object name) is matched against policy resources as "bucket/", so an object-only pattern such as
/// "arn:aws:s3:::bucket/*" also matches bucket-level actions. It is read once from
/// MINIO_API_LEGACY_BUCKET_RESOURCE_MATCH=on and can be set with SetLegacyBucketResourceMatch.
static LEGACY_BUCKET_RESOURCE_MATCH: Lazy<AtomicBool> =
    Lazy::new(|| AtomicBool::new(std::env::var("MINIO_API_LEGACY_BUCKET_RESOURCE_MATCH").map_or(false, |v| v == "on")));

/// SetLegacyBucketResourceMatch toggles the compatibility shim documented on legacyBucketResourceMatch. Call it
/// once during startup, before serving requests.
pub fn SetLegacyBucketResourceMatch(enabled: bool) {
    LEGACY_BUCKET_RESOURCE_MATCH.store(enabled, Ordering::SeqCst);
}

/// sensitive_bucket_resource - the resource string of a bucket level request and whether its trailing slash was
/// withheld (an Allow statement evaluated for a sensitive bucket-level write with the legacy shim off).
fn build_resource(statement: &Statement, args: &Args) -> (String, bool) {
    let mut resource = args.BucketName.clone();
    if args.ObjectName != "" {
        if !args.ObjectName.starts_with('/') {
            resource.push('/');
        }
        resource.push_str(&args.ObjectName);
        return (resource, false);
    }
    if args.BucketName == "" {
        // Preserve the "/" sentinel used by KMS two-phase authorization (empty bucket and empty object).
        resource.push('/');
        return (resource, false);
    }
    if LEGACY_BUCKET_RESOURCE_MATCH.load(Ordering::SeqCst)
        || statement.Effect != Allow
        || !isSensitiveBucketMutation(args.Action)
    {
        resource.push('/');
        return (resource, false);
    }
    (resource, true)
}

impl Statement {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn IsAllowed(&self, args: &Args) -> bool {
        self.IsAllowedPtr(args)
    }

    /// IsAllowedPtr - checks given policy args is allowed to continue the Rest API.
    pub fn IsAllowedPtr(&self, args: &Args) -> bool {
        self.Effect.IsAllowed(self.check(args))
    }

    /// normalize_table_resource - the canonical tables form of the resource of a plain S3 data-path request that a
    /// tables statement implicitly covers; None when the request cannot be a table data request.
    fn normalize_table_resource(&self, args: &Args, resource: &str) -> Option<String> {
        if isTableResourceString(resource) {
            return Some(resource.to_string());
        }
        if args.BucketName == "" || args.ObjectName == "" {
            return None;
        }
        let objectName = args.ObjectName.split('/').next().unwrap_or("");
        let resource = format!("bucket/{}/table/{}", args.BucketName, objectName);
        isTableResourceString(&resource).then_some(resource)
    }

    fn ignore_resource_match(&self) -> bool {
        self.isSTS() || (self.isAdmin() && !self.hasAdminResource())
    }

    fn resources_admit(&self, resource: &str, args: &Args, ignore: bool) -> bool {
        ignore || self.Resources.is_empty() || self.Resources.Match(resource, &args.ConditionValues)
    }

    fn check(&self, args: &Args) -> bool {
        if (!self.Actions.Match(args.Action) && !self.Actions.IsEmpty()) || self.NotActions.Match(args.Action) {
            return false;
        }
        let (mut resource, withheld) = build_resource(self, args);
        if self.isTable() && !TableAction(args.Action).IsValid() {
            match self.normalize_table_resource(args, &resource) {
                Some(r) => resource = r,
                None => return false,
            }
        }
        if self.isKMS() && (resource == "/" || self.Resources.is_empty()) {
            // KMS statements ignored Resources in previous versions; "/" evaluates a statement without a resource.
            return self.Conditions.Evaluate(&args.ConditionValues);
        }
        let ignore = self.ignore_resource_match();
        if !self.resources_admit(&resource, args, ignore) {
            return false;
        }
        if withheld {
            // Restore the historical "bucket/" form: the hardening must only ever remove a grant, never create one.
            resource.push('/');
            if !self.resources_admit(&resource, args, ignore) {
                return false;
            }
        }
        if !ignore && !self.NotResources.is_empty() && self.NotResources.Match(&resource, &args.ConditionValues) {
            return false;
        }
        self.Conditions.Evaluate(&args.ConditionValues)
    }

    /// validateActionTypes rejects statements that mix actions from different namespaces.
    pub(super) fn validateActionTypes(&self) -> Result<()> {
        let actions = if self.Actions.is_empty() { &self.NotActions } else { &self.Actions };
        let mut kinds = [false; 6];
        for action in actions.iter() {
            kinds[action_kind(*action)] = true;
        }
        if kinds.iter().filter(|b| **b).count() > 1 {
            return Err(perr!("mixing action types in the same statement is not allowed"));
        }
        Ok(())
    }

    fn any_action(&self, f: impl Fn(Action) -> bool) -> bool {
        self.Actions.iter().any(|a| f(*a))
    }

    pub(super) fn isAdmin(&self) -> bool {
        self.any_action(|a| AdminAction(a.0).IsValid())
    }

    /// hasAdminResource reports whether any action in this statement is a bucket-scoped admin action.
    pub(super) fn hasAdminResource(&self) -> bool {
        self.any_action(|a| AdminAction(a.0).HasResource())
    }

    pub(super) fn isSTS(&self) -> bool {
        self.any_action(|a| STSAction(a).IsValid())
    }

    pub(super) fn isKMS(&self) -> bool {
        self.any_action(|a| KMSActionIsValid(a.0))
    }

    pub(super) fn isTable(&self) -> bool {
        self.any_action(|a| TableAction(a).IsValid())
    }

    pub(super) fn isVectors(&self) -> bool {
        self.any_action(|a| VectorsAction(a).IsValid())
    }

    /// check_keys - every condition key of the statement has to be supported by the action.
    fn check_keys(&self, action: Action, supported: &condition::KeySet) -> Result<()> {
        let keyDiff = self.Conditions.Keys().Difference(supported);
        if !keyDiff.IsEmpty() {
            return Err(perr!("unsupported condition keys '{}' used for action '{}'", keyDiff.String(), action));
        }
        Ok(())
    }

    /// check_resource_kinds - the Resources / NotResources of an S3-like statement need a bucket or object pattern.
    fn check_resource_kinds(&self, action: Action) -> Result<()> {
        if !self.Resources.is_empty() && !self.Resources.ObjectResourceExists() && !self.Resources.BucketResourceExists() {
            return Err(perr!("unsupported Resource found {} for action {}", self.Resources.String(), action));
        }
        if !self.NotResources.is_empty()
            && !self.NotResources.ObjectResourceExists()
            && !self.NotResources.BucketResourceExists()
        {
            return Err(perr!("unsupported NotResource found {} for action {}", self.NotResources.String(), action));
        }
        Ok(())
    }

    fn check_resource_presence(&self) -> Result<()> {
        if self.Resources.is_empty() && self.NotResources.is_empty() {
            return Err(perr!("Resource must not be empty"));
        }
        if !self.Resources.is_empty() && !self.NotResources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same statement"));
        }
        Ok(())
    }

    fn validate_sts(&self) -> Result<()> {
        self.Actions.ValidateSTS()?;
        for action in self.Actions.iter() {
            self.check_keys(*action, &sts_action_keys(action.0))?;
        }
        Ok(())
    }

    fn validate_kms(&self) -> Result<()> {
        self.Actions.ValidateKMS()?;
        self.Resources.ValidateKMS()?;
        self.NotResources.ValidateKMS()
    }

    /// validate_tabular - the common part of the tables and vectors validation.
    fn validate_tabular(&self, keys: fn(Action) -> condition::KeySet, validate_res: fn(&ResourceSet) -> Result<()>) -> Result<()> {
        for action in self.Actions.iter() {
            self.check_keys(*action, &keys(*action))?;
        }
        self.check_resource_presence()?;
        validate_res(&self.Resources)?;
        validate_res(&self.NotResources)?;
        for action in self.Actions.iter() {
            self.check_resource_kinds(*action)?;
        }
        Ok(())
    }

    fn validate_table(&self) -> Result<()> {
        self.Actions.ValidateTable()?;
        self.validate_tabular(table_action_keys, ResourceSet::ValidateTable)
    }

    fn validate_vectors(&self) -> Result<()> {
        self.Actions.ValidateVectors()?;
        self.validate_tabular(vectors_action_keys, ResourceSet::ValidateVectors)
    }

    fn validate_s3(&self) -> Result<()> {
        if !self.SID.IsValid() {
            return Err(perr!("invalid SID {}", self.SID));
        }
        self.check_resource_presence()?;
        self.Resources.ValidateS3()?;
        self.NotResources.ValidateS3()?;
        self.Actions.Validate()?;
        for action in self.Actions.iter() {
            self.check_resource_kinds(*action)?;
            self.check_keys(*action, &IAMActionConditionKeyMap.Lookup(*action))?;
        }
        Ok(())
    }

    fn validate_basics(&self) -> Result<()> {
        if !self.Effect.IsValid() {
            return Err(perr!("invalid Effect {}", self.Effect));
        }
        if self.Actions.is_empty() && self.NotActions.is_empty() {
            return Err(perr!("Action must not be empty"));
        }
        if !self.Actions.is_empty() && !self.NotActions.is_empty() {
            return Err(perr!("Action and NotAction cannot be specified in the same statement"));
        }
        self.validateActionTypes()
    }

    /// isValid - checks whether statement is valid or not.
    pub fn isValid(&self) -> Result<()> {
        self.validate_basics()?;
        if self.isAdmin() {
            return self.validateAdmin(false);
        }
        if self.isSTS() {
            return self.validate_sts();
        }
        if self.isKMS() {
            return self.validate_kms();
        }
        if self.isTable() {
            return self.validate_table();
        }
        if self.isVectors() {
            return self.validate_vectors();
        }
        self.validate_s3()
    }

    /// isValidStrict applies additional checks for new policies. It rejects admin statements that specify both
    /// Resource and NotResource, enforces that bucket-scoped admin actions have well-formed Resource ARNs, etc.
    pub fn isValidStrict(&self) -> Result<()> {
        self.validate_basics()?;
        self.Resources.ValidateStrict()?;
        self.NotResources.ValidateStrict()?;
        if self.isAdmin() {
            return self.validateAdmin(true);
        }
        // For non-admin types, delegate to the standard path which already enforces Resource/NotResource conflicts.
        self.isValid()
    }

    /// validateAdmin validates an admin statement. When strict is true, Resource and NotResource in the same
    /// statement is rejected, and Resources on bucket-scoped actions are validated as S3 ARNs.
    pub(super) fn validateAdmin(&self, strict: bool) -> Result<()> {
        self.Actions.ValidateAdmin()?;
        for action in self.Actions.iter() {
            self.check_keys(*action, &admin_action_keys(action.0))?;
        }
        if !strict {
            return Ok(());
        }
        if !self.Resources.is_empty() && !self.NotResources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same admin statement"));
        }
        if self.hasAdminResource() {
            self.Resources.ValidateS3()?;
            self.NotResources.ValidateS3()?;
        }
        Ok(())
    }

    /// Validate - validates Statement is for given bucket or not.
    pub fn Validate(&self) -> Result<()> {
        self.isValid()
    }

    /// ValidateStrict validates the statement with strict rules suitable for new policy creation.
    pub fn ValidateStrict(&self) -> Result<()> {
        self.isValidStrict()
    }

    /// Equals checks if two statements are equal
    pub fn Equals(&self, st: &Statement) -> bool {
        self.Effect == st.Effect
            && self.Actions.Equals(&st.Actions)
            && self.NotActions.Equals(&st.NotActions)
            && self.Resources.Equals(&st.Resources)
            && self.NotResources.Equals(&st.NotResources)
            && self.Conditions.Equals(&st.Conditions)
    }

    /// Clone clones Statement structure
    pub fn Clone(&self) -> Statement {
        self.clone()
    }
}

/// action_kind - the namespace slot validateActionTypes counts: s3, admin, sts, kms, table, vectors.
fn action_kind(action: Action) -> usize {
    if AdminAction(action.0).IsValid() {
        1
    } else if STSAction(action).IsValid() {
        2
    } else if KMSActionIsValid(action.0) {
        3
    } else if TableAction(action).IsValid() {
        4
    } else if VectorsAction(action).IsValid() {
        5
    } else {
        0
    }
}

/// NewStatement - creates new statement.
pub fn NewStatement(sid: ID, effect: Effect, actionSet: ActionSet, resourceSet: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { SID: sid, Effect: effect, Actions: actionSet, Resources: resourceSet, Conditions: conditions, ..Default::default() }
}

/// NewStatementWithNotResource - creates new statement with NotResource.
pub fn NewStatementWithNotResource(sid: ID, effect: Effect, actions: ActionSet, notResources: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { SID: sid, Effect: effect, Actions: actions, NotResources: notResources, Conditions: conditions, ..Default::default() }
}

/// NewStatementWithNotAction - creates new statement with NotAction.
pub fn NewStatementWithNotAction(sid: ID, effect: Effect, notActions: ActionSet, resources: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { SID: sid, Effect: effect, NotActions: notActions, Resources: resources, Conditions: conditions, ..Default::default() }
}
