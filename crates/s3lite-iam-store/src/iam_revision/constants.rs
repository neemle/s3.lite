use crate::*;
use crate::admin_types;

// This signed claim records the parent's revocation boundary at issuance.
// Unlike UpdatedAt, it cannot advance when an offline site edits an old child.
// It travels in the existing service-account Claims and STS SessionToken fields.
pub const IAM_PARENT_REVOCATION_CLAIM: &str = "siloParentRevocation";

// The order the deletions are replayed to a peer in.
pub(super) const DELETION_REPLAY_ORDER: [&str; 6] = [
    admin_types::SRIAM_ITEM_POLICY_MAPPING,
    admin_types::SRIAM_ITEM_IAM_USER,
    admin_types::SRIAM_ITEM_SVC_ACC,
    IAM_STS_DELETE_TYPE,
    admin_types::SRIAM_ITEM_GROUP_INFO,
    admin_types::SRIAM_ITEM_POLICY,
];
