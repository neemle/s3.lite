use crate::domain::policy::condition;
use crate::domain::policy::action::{
    IAM_ACTION_CONDITION_KEY_MAP, STSAction, TableAction, VectorsAction, admin_action_keys,
    is_sensitive_bucket_mutation, kms_action_is_valid, sts_action_keys, table_action_keys,
    vectors_action_keys,
};
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::policy::Args;
use crate::domain::policy::resource::{ResourceSet, is_table_resource_string};
use crate::domain::policy::types::{ALLOW, Action, AdminAction, Effect, ID, errorf};
use crate::prelude::Result;
use std::sync::LazyLock;
use crate::domain::policy::statement::statement::Statement;
use crate::domain::policy::statement::constants::LEGACY_BUCKET_RESOURCE_MATCH;

/// sensitive_bucket_resource - the resource string of a bucket level request and whether its trailing slash was
/// withheld (an Allow statement evaluated for a sensitive bucket-level write with the legacy shim off).
pub(super) fn build_resource(statement: &Statement, args: &Args) -> (String, bool) {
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
    if *LEGACY_BUCKET_RESOURCE_MATCH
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
