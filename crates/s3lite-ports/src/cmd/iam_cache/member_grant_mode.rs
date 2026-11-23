use s3lite_time::Timestamp;
use std::collections::HashMap;

// memberGrantMode - how the members of a group record are granted: by an edit of the group, or by the replication of
// a record of `origin` (`grants` are the member grants of a versioned record).
pub(super) struct MemberGrantMode {
    pub(super) origin: Timestamp,
    pub(super) replicated: bool,
    pub(super) grants: Option<HashMap<String, Timestamp>>,
}
