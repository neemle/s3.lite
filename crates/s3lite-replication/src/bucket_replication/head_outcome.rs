use crate::*;
use crate::prelude::*;

/// What the target answered when asked about the version that is to be replicated.
pub enum HeadOutcome {
    /// The target holds the version as it is. `recorded` tells that the action `none` goes into the result:
    /// the replication was kicked off by a PutObject that may have completed, or an existing object resync asked for it.
    InSync { recorded: bool },
    /// The version, or only its metadata, is to be sent with this action.
    Apply(ReplicationAction),
    /// The target answered with an error the replication cannot go on with.
    Rejected(Error),
}
