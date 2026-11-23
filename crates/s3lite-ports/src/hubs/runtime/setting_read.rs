use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;

/// The snapshot a [`SettingCell::read`] hands out: derefs to the value; `clone()` copies the VALUE (as on the guard of a lock).
#[derive(Debug)]
pub struct SettingRead<T>(pub(super) Arc<T>);

impl<T> SettingRead<T> {
/// The shared snapshot itself.
    pub fn into_arc(self) -> Arc<T> {
        self.0
    }
}

impl<T: Clone> SettingRead<T> {
/// A copy of the value.
    #[allow(clippy::should_implement_trait)]
    pub fn clone(&self) -> T {
        (*self.0).clone()
    }
}

impl<T> std::ops::Deref for SettingRead<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
