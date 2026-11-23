use crate::prelude::Error;

/// authError marks authentication failures without changing the returned
/// message, so callers can distinguish auth failures from upstream outages.
#[derive(Debug)]
pub(super) struct AuthError(pub(super) Error);

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for AuthError {}
