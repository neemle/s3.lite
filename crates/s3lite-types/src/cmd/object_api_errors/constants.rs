use crate::cmd::object_api_errors::object_err::{bucket_err_rules, object_err_rules, quorum_err_rules};
use crate::cmd::object_api_errors::object_err_rule::ObjectErrRule;
use crate::cmd::object_api_errors::RQErrType;

// The storage errors toObjectErr converts, in the order they are matched.
pub(super) static OBJECT_ERR_RULES: std::sync::LazyLock<Vec<ObjectErrRule>> = std::sync::LazyLock::new(|| {
    let mut rules = bucket_err_rules();
    rules.extend(object_err_rules());
    rules.extend(quorum_err_rules());
    rules
});

// RQInsufficientOnlineDrives - not enough online drives.
pub const RQ_INSUFFICIENT_ONLINE_DRIVES: RQErrType = RQErrType(1 << 0);

// RQInconsistentMeta - inconsistent metadata.
pub const RQ_INCONSISTENT_META: RQErrType = RQErrType(1 << 1);
