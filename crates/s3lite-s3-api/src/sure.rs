//! The steps of a request that cannot fail: a document written to memory, a reader that was made a moment ago and takes the key
//! it is given. Their failure would be a defect of the server, not an answer to the client: it is a panic that the stack
//! turns into an `InternalError` reply (and logs with its backtrace). The one place that says so.

/// The value of a step that cannot fail.
pub(crate) fn sure<T, E: std::fmt::Debug>(outcome: Result<T, E>) -> T {
    outcome.expect("a step that cannot fail failed")
}

#[cfg(test)]
mod tests;
