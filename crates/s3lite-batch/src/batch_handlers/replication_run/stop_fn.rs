use std::sync::Arc;
use crate::prelude::Error;

/// Stops a run on an error: a denial of the submitter refuses the job, any error ends the attempt.
pub(super) type StopFn = Arc<dyn Fn(Error) + Send + Sync>;
