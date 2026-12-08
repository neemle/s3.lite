use crate::prelude::Result;
use anyhow::bail;

const DESCRIPTION_BYTE_LIMIT: usize = 256;

pub(super) fn ensure_description(description: &str) -> Result<()> {
    if description.len() > DESCRIPTION_BYTE_LIMIT {
        bail!("description must be at most 256 characters");
    }
    Ok(())
}

#[cfg(test)]
#[path = "service_account_rules_tests.rs"]
mod tests;
