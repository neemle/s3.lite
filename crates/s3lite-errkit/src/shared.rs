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
    pub(crate) fn io_error(&self) -> std::io::Error {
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

/// Transparent: prints like the shared error and continues with that error's own `source()` chain.
impl std::error::Error for Shared {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&**self.0)
    }
}

impl From<anyhow::Error> for Shared {
    fn from(err: anyhow::Error) -> Shared {
        Shared::new(err)
    }
}

/// The shared error itself (`&Shared` where an `&anyhow::Error` is wanted).
impl std::ops::Deref for Shared {
    type Target = anyhow::Error;

    fn deref(&self) -> &anyhow::Error {
        &self.0
    }
}

/// A copy of an `io::Error` that keeps the kind, the OS error code and a [`Shared`] payload (the typed failure of an
/// `AsyncRead` chain); any other payload is reduced to its text.
pub fn dup_io(err: &std::io::Error) -> std::io::Error {
    if let Some(shared) = err.get_ref().and_then(|inner| inner.downcast_ref::<Shared>()) {
        return std::io::Error::new(err.kind(), shared.clone());
    }
    match err.raw_os_error() {
        Some(code) => std::io::Error::from_raw_os_error(code),
        None => std::io::Error::new(err.kind(), err.to_string()),
    }
}

/// A copy of the failure held in `slot`, for a second owner: the failure moves behind a [`Shared`] that stays in `slot`
/// and backs the returned copy as well. Sharing again an error that already is a [`Shared`] adds no wrapper.
pub fn share_slot(slot: &mut Option<anyhow::Error>) -> Option<anyhow::Error> {
    slot.take().map(|err| {
        let shared = err.downcast::<Shared>().unwrap_or_else(Shared::new);
        *slot = Some(shared.error());
        shared.error()
    })
}

/// [`share_slot`] for every slot (the per-drive errors of a quorum operation).
pub fn share_slots(slots: &mut [Option<anyhow::Error>]) -> Vec<Option<anyhow::Error>> {
    slots.iter_mut().map(share_slot).collect()
}
