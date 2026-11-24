use crate::hubs::runtime::SettingCell;

/// Edit access to a [`SettingCell`]; see [`SettingCell::write`].
pub struct SettingWrite<'a, T: Clone> {
    pub(super) value: T,
    pub(super) cell: &'a SettingCell<T>,
    pub(super) _guard: parking_lot::MutexGuard<'a, ()>,
}

impl<T: Clone> std::ops::Deref for SettingWrite<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: Clone> std::ops::DerefMut for SettingWrite<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T: Clone> Drop for SettingWrite<'_, T> {
    fn drop(&mut self) {
        self.cell.publisher().publish(self.value.clone());
    }
}
