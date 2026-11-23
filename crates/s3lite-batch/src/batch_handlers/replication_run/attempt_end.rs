use crate::prelude::Result;

/// How an attempt of a run ended.
pub(super) enum AttemptEnd {
    Finished(Result<()>),
    Failed,
    Succeeded,
}
