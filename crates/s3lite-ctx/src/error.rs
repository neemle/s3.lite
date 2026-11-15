//! Why a context ended, and the classification helpers for errors that travel through `anyhow`.

use anyhow::Error;

const CANCELED_TEXT: &str = "context canceled";
const DEADLINE_TEXT: &str = "context deadline exceeded";

/// The reason `Ctx::err` reports once a context is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CtxError {
    #[error("context canceled")]
    Canceled,
    #[error("context deadline exceeded")]
    DeadlineExceeded,
}

/// True when `err`, or any error in its source chain, says the operation was canceled.
///
/// Matches by variant and by message: the same text also arrives from peers over REST and grid as a plain string.
pub fn is_canceled(err: &Error) -> bool {
    chain_has(err, CANCELED_TEXT)
}

/// True when `err`, or any error in its source chain, says a deadline was exceeded (same matching as [`is_canceled`]).
pub fn is_deadline_exceeded(err: &Error) -> bool {
    chain_has(err, DEADLINE_TEXT)
}

fn chain_has(err: &Error, text: &str) -> bool {
    err.chain().any(|link| link.to_string() == text)
}
