use crate::prelude::Result;
use futures::TryFutureExt;
use std::future::Future;

/// Goes on with `next` when `first` is Ok, and ends with its error otherwise. For a step that cannot fail with the arguments the
/// callers make it with: its error is passed on inside the library, so that no branch of the caller waits for a failure that
/// cannot happen.
pub(crate) async fn continue_with<T, U, F, Fut>(first: Result<T>, next: F) -> Result<U>
where
    F: FnOnce(T) -> Fut,
    Fut: Future<Output = Result<U>>,
{
    futures::future::ready(first).and_then(next).await
}
#[cfg(test)]
#[path = "chain_tests.rs"]
mod chain_tests;
