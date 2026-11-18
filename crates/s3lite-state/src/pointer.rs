use crate::NotInitialized;
use arc_swap::ArcSwapOption;
use std::sync::Arc;

/// Go `atomic.Pointer[T]`: `Load()` returns the pointer (an empty pointer is a [`NotInitialized`] panic), `Store(p)`
/// replaces it.
pub struct AtomicPointer<T>(ArcSwapOption<T>);

impl<T> AtomicPointer<T> {
    pub const fn new() -> Self {
        AtomicPointer(ArcSwapOption::const_empty())
    }

    /// The current value, or the typed error while the pointer is empty.
    pub fn try_load(&self) -> Result<Arc<T>, NotInitialized> {
        self.0.load_full().ok_or_else(NotInitialized::of::<T>)
    }

    /// The current value; an empty pointer raises [`NotInitialized`].
    pub fn load(&self) -> Arc<T> {
        match self.try_load() {
            Ok(value) => value,
            Err(error) => error.raise(),
        }
    }

    pub fn store<P: Into<Arc<T>>>(&self, value: P) {
        self.0.store(Some(value.into()));
    }

    pub fn is_nil(&self) -> bool {
        self.0.load().is_none()
    }
}

impl<T> Default for AtomicPointer<T> {
    fn default() -> Self {
        Self::new()
    }
}
