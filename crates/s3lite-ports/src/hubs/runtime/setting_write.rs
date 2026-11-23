use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::setting_cell::SettingCell;

/// Edit access to a [`SettingCell`]; see [`SettingCell::write`].
pub struct SettingWrite<'a, T: Clone> {
    pub(super) value: Option<T>,
    pub(super) cell: &'a SettingCell<T>,
    pub(super) _guard: parking_lot::MutexGuard<'a, ()>,
}

impl<T: Clone> std::ops::Deref for SettingWrite<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("the value is taken only when the guard drops")
    }
}

impl<T: Clone> std::ops::DerefMut for SettingWrite<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("the value is taken only when the guard drops")
    }
}

impl<T: Clone> Drop for SettingWrite<'_, T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            self.cell.publisher().publish(value);
        }
    }
}
