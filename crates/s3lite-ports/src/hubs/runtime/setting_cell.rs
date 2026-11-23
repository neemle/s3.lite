use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::config_view::ConfigView;
use crate::hubs::runtime::config_publisher::ConfigPublisher;
use crate::hubs::runtime::setting_read::SettingRead;
use crate::hubs::runtime::setting_write::SettingWrite;

/// A setting that the process state owns and that is published as a snapshot on every change (DOS-106). The read side is
/// a [`ConfigView`] handed to the services that must not know the process state; the owner keeps the lock-style accessors
/// (`read`, `write`) of the `RwLock` the setting used to sit in, so that its writers (the boot code, the config applier and
/// the tests) are not rewritten. `new` is `const` (the cell sits in a `static` state); the publisher is built on first use.
pub struct SettingCell<T> {
    pub(super) init: fn() -> T,
    pub(super) cell: std::sync::OnceLock<ConfigPublisher<T>>,
    pub(super) writers: parking_lot::Mutex<()>,
}

impl<T> SettingCell<T> {
pub const fn new(init: fn() -> T) -> Self {
        Self { init, cell: std::sync::OnceLock::new(), writers: parking_lot::Mutex::new(()) }
    }

pub(super) fn publisher(&self) -> &ConfigPublisher<T> {
        self.cell.get_or_init(|| ConfigPublisher::new((self.init)()))
    }

/// The read handle of the setting: always the latest snapshot.
    pub fn view(&self) -> ConfigView<T> {
        self.publisher().view()
    }

/// The read handle by reference (a state that lives for the process hands out `&'static` handles, which are `Copy`).
    pub fn view_ref(&self) -> &ConfigView<T> {
        self.publisher().view_ref()
    }

/// The setting as of now (a shared snapshot, never torn); derefs to the value like the read guard of the lock it replaces.
    pub fn read(&self) -> SettingRead<T> {
        SettingRead(self.publisher().view().snapshot())
    }

/// Replaces the setting.
    pub fn set(&self, value: T) {
        let _writer = self.writers.lock();
        self.publisher().publish(value);
    }
}

impl<T: Clone> SettingCell<T> {
/// Edit access: the guard derefs to a copy of the setting and publishes it when it is dropped (writers exclude each other).
    pub fn write(&self) -> SettingWrite<'_, T> {
        let guard = self.writers.lock();
        SettingWrite { value: Some(self.read().clone()), cell: self, _guard: guard }
    }

/// Edits the setting in place and publishes the result.
    pub fn update<R>(&self, edit: impl FnOnce(&mut T) -> R) -> R {
        let mut guard = self.write();
        edit(&mut guard)
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for SettingCell<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("SettingCell").field(&*self.read()).finish()
    }
}

impl<T> Default for SettingCell<T>
where
    T: Default,
{
    fn default() -> Self {
        Self::new(T::default)
    }
}
