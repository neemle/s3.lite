use anyhow::{Error, Result};

/// Outcome of one group: `Err` aborts the reload, `Ok(Some(e))` is reported after the server config was updated.
pub type Applied = Result<Option<Error>>;
