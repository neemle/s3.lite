//! Statement: evaluation and validation of one IAM policy statement (statement.go).
use super::*;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Statement - iam policy statement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statement {
    pub sid: ID,
    pub effect: Effect,
    pub actions: ActionSet,
    pub not_actions: ActionSet,
    pub resources: ResourceSet,
    pub not_resources: ResourceSet,
    pub conditions: condition::Functions,
}

/// legacyBucketResourceMatch, when true, restores the historical behavior in which a bucket-level request (empty
/// object name) is matched against policy resources as "bucket/", so an object-only pattern such as
/// "arn:aws:s3:::bucket/*" also matches bucket-level actions. It is read once from
/// S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH=on and can be set with SetLegacyBucketResourceMatch.
static LEGACY_BUCKET_RESOURCE_MATCH: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(s3lite_kernel::pkg::envname::var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH").is_some_and(|mode| mode == "on")));

/// SetLegacyBucketResourceMatch toggles the compatibility shim documented on legacyBucketResourceMatch. Call it
/// once during startup, before serving requests.
pub fn set_legacy_bucket_resource_match(enabled: bool) {
    LEGACY_BUCKET_RESOURCE_MATCH.store(enabled, Ordering::SeqCst);
}

/// sensitive_bucket_resource - the resource string of a bucket level request and whether its trailing slash was
/// withheld (an Allow statement evaluated for a sensitive bucket-level write with the legacy shim off).
fn build_resource(statement: &Statement, args: &Args) -> (String, bool) {
    let mut resource = args.bucket_name.clone();
    if args.object_name != "" {
        if !args.object_name.starts_with('/') {
            resource.push('/');
        }
        resource.push_str(&args.object_name);
        return (resource, false);
    }
    if args.bucket_name == "" {
        // Preserve the "/" sentinel used by KMS two-phase authorization (empty bucket and empty object).
        resource.push('/');
        return (resource, false);
    }
    if LEGACY_BUCKET_RESOURCE_MATCH.load(Ordering::SeqCst)
        || statement.effect != ALLOW
        || !is_sensitive_bucket_mutation(args.action)
    {
        resource.push('/');
        return (resource, false);
    }
    (resource, true)
}

impl Statement {
    /// IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub fn is_allowed(&self, args: &Args) -> bool {
        self.is_allowed_ptr(args)
    }

    /// IsAllowedPtr - checks given policy args is allowed to continue the Rest API.
    pub fn is_allowed_ptr(&self, args: &Args) -> bool {
        self.effect.is_allowed(self.check(args))
    }

    /// normalize_table_resource - the canonical tables form of the resource of a plain S3 data-path request that a
    /// tables statement implicitly covers; None when the request cannot be a table data request.
    fn normalize_table_resource(&self, args: &Args, resource: &str) -> Option<String> {
        if is_table_resource_string(resource) {
            return Some(resource.to_string());
        }
        if args.bucket_name == "" || args.object_name == "" {
            return None;
        }
        let object_name = args.object_name.split('/').next().unwrap_or("");
        let resource = format!("bucket/{}/table/{}", args.bucket_name, object_name);
        is_table_resource_string(&resource).then_some(resource)
    }

    fn ignore_resource_match(&self) -> bool {
        self.is_sts() || (self.is_admin() && !self.has_admin_resource())
    }

    fn resources_admit(&self, resource: &str, args: &Args, ignore: bool) -> bool {
        ignore || self.resources.is_empty() || self.resources.match_(resource, &args.condition_values)
    }

    fn check(&self, args: &Args) -> bool {
        if (!self.actions.match_(args.action) && !self.actions.is_blank()) || self.not_actions.match_(args.action) {
            return false;
        }
        let (mut resource, withheld) = build_resource(self, args);
        if self.is_table() && !TableAction(args.action).is_valid() {
            match self.normalize_table_resource(args, &resource) {
                Some(normalized) => resource = normalized,
                None => return false,
            }
        }
        if self.is_kms() && (resource == "/" || self.resources.is_empty()) {
            // KMS statements ignored Resources in previous versions; "/" evaluates a statement without a resource.
            return self.conditions.evaluate(&args.condition_values);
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
        if !ignore && !self.not_resources.is_empty() && self.not_resources.match_(&resource, &args.condition_values) {
            return false;
        }
        self.conditions.evaluate(&args.condition_values)
    }

    /// validateActionTypes rejects statements that mix actions from different namespaces.
    pub(super) fn validate_action_types(&self) -> Result<()> {
        let actions = if self.actions.is_empty() { &self.not_actions } else { &self.actions };
        let mut kinds = [false; 6];
        for action in actions.iter() {
            kinds[action_kind(*action)] = true;
        }
        if kinds.iter().filter(|flag| **flag).count() > 1 {
            return Err(perr!("mixing action types in the same statement is not allowed"));
        }
        Ok(())
    }

    fn any_action(&self, f: impl Fn(Action) -> bool) -> bool {
        self.actions.iter().any(|action| f(*action))
    }

    pub(super) fn is_admin(&self) -> bool {
        self.any_action(|action| AdminAction(action.0).is_valid())
    }

    /// hasAdminResource reports whether any action in this statement is a bucket-scoped admin action.
    pub(super) fn has_admin_resource(&self) -> bool {
        self.any_action(|action| AdminAction(action.0).has_resource())
    }

    pub(super) fn is_sts(&self) -> bool {
        self.any_action(|action| STSAction(action).is_valid())
    }

    pub(super) fn is_kms(&self) -> bool {
        self.any_action(|action| kms_action_is_valid(action.0))
    }

    pub(super) fn is_table(&self) -> bool {
        self.any_action(|action| TableAction(action).is_valid())
    }

    pub(super) fn is_vectors(&self) -> bool {
        self.any_action(|action| VectorsAction(action).is_valid())
    }

    /// check_keys - every condition key of the statement has to be supported by the action.
    fn check_keys(&self, action: Action, supported: &condition::KeySet) -> Result<()> {
        let key_diff = self.conditions.key_list().difference(supported);
        if !key_diff.is_blank() {
            return Err(perr!("unsupported condition keys '{}' used for action '{}'", key_diff.string(), action));
        }
        Ok(())
    }

    fn check_resource_presence(&self) -> Result<()> {
        if self.resources.is_empty() && self.not_resources.is_empty() {
            return Err(perr!("Resource must not be empty"));
        }
        if !self.resources.is_empty() && !self.not_resources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same statement"));
        }
        Ok(())
    }

    fn validate_sts(&self) -> Result<()> {
        self.actions.validate_sts()?;
        for action in self.actions.iter() {
            self.check_keys(*action, &sts_action_keys(action.0))?;
        }
        Ok(())
    }

    fn validate_kms(&self) -> Result<()> {
        self.actions.validate_kms()?;
        self.resources.validate_kms()?;
        self.not_resources.validate_kms()
    }

    /// validate_tabular - the common part of the tables and vectors validation.
    fn validate_tabular(&self, keys: fn(Action) -> condition::KeySet, validate_res: fn(&ResourceSet) -> Result<()>) -> Result<()> {
        for action in self.actions.iter() {
            self.check_keys(*action, &keys(*action))?;
        }
        self.check_resource_presence()?;
        validate_res(&self.resources)?;
        validate_res(&self.not_resources)?;
        Ok(())
    }

    fn validate_table(&self) -> Result<()> {
        self.actions.validate_table()?;
        self.validate_tabular(table_action_keys, ResourceSet::validate_table)
    }

    fn validate_vectors(&self) -> Result<()> {
        self.actions.validate_vectors()?;
        self.validate_tabular(vectors_action_keys, ResourceSet::validate_vectors)
    }

    fn validate_s3(&self) -> Result<()> {
        self.check_resource_presence()?;
        self.resources.validate_s3()?;
        self.not_resources.validate_s3()?;
        self.actions.ensure_valid()?;
        for action in self.actions.iter() {
            self.check_keys(*action, &IAM_ACTION_CONDITION_KEY_MAP.lookup(*action))?;
        }
        Ok(())
    }

    fn validate_basics(&self) -> Result<()> {
        if !self.effect.is_valid() {
            return Err(perr!("invalid Effect {}", self.effect));
        }
        if self.actions.is_empty() && self.not_actions.is_empty() {
            return Err(perr!("Action must not be empty"));
        }
        if !self.actions.is_empty() && !self.not_actions.is_empty() {
            return Err(perr!("Action and NotAction cannot be specified in the same statement"));
        }
        self.validate_action_types()
    }

    /// isValid - checks whether statement is valid or not.
    pub fn is_valid(&self) -> Result<()> {
        self.validate_basics()?;
        if self.is_admin() {
            return self.validate_admin(false);
        }
        if self.is_sts() {
            return self.validate_sts();
        }
        if self.is_kms() {
            return self.validate_kms();
        }
        if self.is_table() {
            return self.validate_table();
        }
        if self.is_vectors() {
            return self.validate_vectors();
        }
        self.validate_s3()
    }

    /// isValidStrict applies additional checks for new policies. It rejects admin statements that specify both
    /// Resource and NotResource, enforces that bucket-scoped admin actions have well-formed Resource ARNs, etc.
    pub(crate) fn is_valid_strict(&self) -> Result<()> {
        self.validate_basics()?;
        self.resources.validate_strict()?;
        self.not_resources.validate_strict()?;
        if self.is_admin() {
            return self.validate_admin(true);
        }
        // For non-admin types, delegate to the standard path which already enforces Resource/NotResource conflicts.
        self.is_valid()
    }

    /// validateAdmin validates an admin statement. When strict is true, Resource and NotResource in the same
    /// statement is rejected, and Resources on bucket-scoped actions are validated as S3 ARNs.
    pub(super) fn validate_admin(&self, strict: bool) -> Result<()> {
        self.actions.validate_admin()?;
        for action in self.actions.iter() {
            self.check_keys(*action, &admin_action_keys(action.0))?;
        }
        if !strict {
            return Ok(());
        }
        if !self.resources.is_empty() && !self.not_resources.is_empty() {
            return Err(perr!("Resource and NotResource cannot be specified in the same admin statement"));
        }
        if self.has_admin_resource() {
            self.resources.validate_s3()?;
            self.not_resources.validate_s3()?;
        }
        Ok(())
    }

    /// Validate - validates Statement is for given bucket or not.
    pub fn ensure_valid(&self) -> Result<()> {
        self.is_valid()
    }

    /// ValidateStrict validates the statement with strict rules suitable for new policy creation.
    pub fn validate_strict(&self) -> Result<()> {
        self.is_valid_strict()
    }

    /// Equals checks if two statements are equal
    pub fn equals(&self, state: &Statement) -> bool {
        self.effect == state.effect
            && self.actions.equals(&state.actions)
            && self.not_actions.equals(&state.not_actions)
            && self.resources.equals(&state.resources)
            && self.not_resources.equals(&state.not_resources)
            && self.conditions.equals(&state.conditions)
    }

    /// Clone clones Statement structure
    pub fn duplicate(&self) -> Statement {
        self.clone()
    }
}

/// action_kind - the namespace slot validateActionTypes counts: s3, admin, sts, kms, table, vectors.
fn action_kind(action: Action) -> usize {
    if AdminAction(action.0).is_valid() {
        1
    } else if STSAction(action).is_valid() {
        2
    } else if kms_action_is_valid(action.0) {
        3
    } else if TableAction(action).is_valid() {
        4
    } else if VectorsAction(action).is_valid() {
        5
    } else {
        0
    }
}

/// NewStatement - creates new statement.
pub fn new_statement(sid: ID, effect: Effect, action_set: ActionSet, resource_set: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { sid: sid, effect: effect, actions: action_set, resources: resource_set, conditions: conditions, ..Default::default() }
}

/// NewStatementWithNotResource - creates new statement with NotResource.
pub fn new_statement_with_not_resource(sid: ID, effect: Effect, actions: ActionSet, not_resources: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { sid: sid, effect: effect, actions: actions, not_resources: not_resources, conditions: conditions, ..Default::default() }
}

/// NewStatementWithNotAction - creates new statement with NotAction.
pub fn new_statement_with_not_action(sid: ID, effect: Effect, not_actions: ActionSet, resources: ResourceSet, conditions: condition::Functions) -> Statement {
    Statement { sid: sid, effect: effect, not_actions: not_actions, resources: resources, conditions: conditions, ..Default::default() }
}
