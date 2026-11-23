use crate::*;
use s3lite_types::reloc::iam::{
    REG_USER, STS_USER, SVC_USER,
};
use crate::iam_sys::watched_record::WatchedRecord;

// The prefixes are tried in this order.
pub(super) const WATCHED_RECORDS: [(&str, WatchedRecord); 8] = [
    (IAM_CONFIG_USERS_PREFIX, WatchedRecord::User(REG_USER)),
    (IAM_CONFIG_STS_PREFIX, WatchedRecord::User(STS_USER)),
    (IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX, WatchedRecord::User(SVC_USER)),
    (IAM_CONFIG_GROUPS_PREFIX, WatchedRecord::Group),
    (IAM_CONFIG_POLICIES_PREFIX, WatchedRecord::Policy),
    (IAM_CONFIG_POLICY_DB_USERS_PREFIX, WatchedRecord::PolicyMapping { user_type: REG_USER, is_group: false }),
    (IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX, WatchedRecord::PolicyMapping { user_type: STS_USER, is_group: false }),
    (IAM_CONFIG_POLICY_DB_GROUPS_PREFIX, WatchedRecord::PolicyMapping { user_type: REG_USER, is_group: true }),
];
