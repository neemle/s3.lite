use std::any::Any;
use std::fmt;

/// A service slot was read before the server installed the service (Go: a nil dereference of `globalX`).
///
/// The API layer maps it to the S3 error `ServerNotInitialized` (HTTP 503) instead of the generic 500 of a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotInitialized {
    /// Rust type name of the missing service (`core::any::type_name`), for logs.
    pub service: &'static str,
}

impl NotInitialized {
    /// The error for service type `T`.
    pub fn of<T: ?Sized>() -> Self {
        NotInitialized { service: std::any::type_name::<T>() }
    }

    /// Unwind with this error as the panic payload (no message string, so recovery code can recognise it).
    pub(crate) fn raise(self) -> ! {
        std::panic::panic_any(self)
    }

    /// The error inside a caught panic payload, if the panic was a [`NotInitialized::raise`].
    pub fn from_payload(payload: &(dyn Any + Send)) -> Option<NotInitialized> {
        payload.downcast_ref::<NotInitialized>().copied()
    }
}

impl fmt::Display for NotInitialized {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "server not initialized: service {} is not installed yet", self.service)
    }
}

impl std::error::Error for NotInitialized {}
