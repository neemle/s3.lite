//! One failure reported to several owners.
//!
//! `anyhow::Error` is not `Clone`, yet the same failure is often kept (a reader that fails for good, the error of
//! one shard shown to the caller and to the log) and handed out again. A [`Shared`] holds the error once behind an
//! `Arc`; every copy is a cheap clone that prints like the original and stays transparent to [`crate::has`] and
//! [`crate::find`], which look inside it. Interfaces that only carry `std::io::Error` (`AsyncRead`, `StreamReader`)
//! take [`Shared::into_io`]: the typed error travels as the payload of the `io::Error` and is found there.
use std::fmt;
use std::sync::Arc;

use crate::find;

#[derive(Clone)]
pub struct Shared(Arc<anyhow::Error>);

impl Shared {
    pub fn new(err: anyhow::Error) -> Shared {
        Shared(Arc::new(err))
    }

    /// A copy of the shared failure as an `anyhow::Error`.
    pub fn error(&self) -> anyhow::Error {
        anyhow::Error::new(self.clone())
    }

    /// A copy of the shared failure as an `io::Error` (the kind of the first `io::Error` in the chain, else `Other`).
    pub fn io_error(&self) -> std::io::Error {
        let kind = find::<anyhow::Error, std::io::Error>(&self.0).map_or(std::io::ErrorKind::Other, std::io::Error::kind);
        std::io::Error::new(kind, self.clone())
    }

    /// Moves `err` behind a `Shared` and returns it as an `io::Error`.
    pub fn into_io(err: anyhow::Error) -> std::io::Error {
        Shared::new(err).io_error()
    }

    /// The shared error, for chain walks.
    pub(crate) fn inner(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        &**self.0
    }
}

impl fmt::Display for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl std::error::Error for Shared {}
