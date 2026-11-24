use crate::domain::policy::action::{
    STSAction, TableAction, VectorsAction,
    is_sensitive_bucket_mutation, kms_action_is_valid,
};
use crate::domain::policy::policy::Args;
use crate::domain::policy::types::{ALLOW, Action, AdminAction};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::statement::constants::LEGACY_BUCKET_RESOURCE_MATCH;

/// sensitive_bucket_resource - the resource string of a bucket level request and whether its trailing slash was
/// withheld (an Allow statement evaluated for a sensitive bucket-level write with the legacy shim off).
pub(super) fn build_resource(statement: &Statement, args: &Args) -> (String, bool) {
    build_resource_with(statement, args, *LEGACY_BUCKET_RESOURCE_MATCH)
}

/// [`build_resource`] with the legacy switch given (the switch is read once per process).
pub(super) fn build_resource_with(statement: &Statement, args: &Args, legacy_match: bool) -> (String, bool) {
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
    if legacy_match
        || statement.effect != ALLOW
        || !is_sensitive_bucket_mutation(args.action)
    {
        resource.push('/');
        return (resource, false);
    }
    (resource, true)
}

/// action_kind - the namespace slot validateActionTypes counts: s3, admin, sts, kms, table, vectors.
pub(super) fn action_kind(action: Action) -> usize {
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
