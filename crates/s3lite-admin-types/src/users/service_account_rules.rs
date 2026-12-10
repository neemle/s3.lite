use crate::prelude::Result;
use anyhow::bail;
use s3lite_time::Timestamp;

const NAME_BYTE_LIMIT: usize = 32;
const DESCRIPTION_BYTE_LIMIT: usize = 256;

pub(super) fn ensure_name(name: &str) -> Result<()> {
    if name.len() > NAME_BYTE_LIMIT {
        bail!("name must be at most 32 characters");
    }
    if name.chars().next().is_some_and(|first| !first.is_ascii_alphabetic()) {
        bail!("name must start with an ASCII letter");
    }
    Ok(())
}

pub(super) fn ensure_expiration(expiration: Option<Timestamp>) -> Result<()> {
    let past = expiration.is_some_and(|end| !end.is_zero() && end != Timestamp::epoch() && end < Timestamp::now());
    if past {
        bail!("the expiration time should be in the future");
    }
    Ok(())
}

pub(super) fn ensure_description(description: &str) -> Result<()> {
    if description.len() > DESCRIPTION_BYTE_LIMIT {
        bail!("description must be at most 256 characters");
    }
    Ok(())
}

#[cfg(test)]
#[path = "service_account_rules_tests.rs"]
mod tests;
