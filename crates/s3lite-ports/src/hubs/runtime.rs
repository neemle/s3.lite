//! Runtime ports (DOS-106): the clock, the randomness and the configuration snapshot a service is handed instead of reading
//! the process state. Time and randomness behind ports make the services deterministic in tests; a `ConfigView` is the
//! snapshot of a configuration that is replaced as a whole when it is reloaded.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;

/// What time it is: the wall clock (stamps on objects and records) and the monotonic clock (durations).
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    fn monotonic(&self) -> Instant;
}

/// The clock of the system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
    fn monotonic(&self) -> Instant {
        Instant::now()
    }
}

/// Where random numbers come from (jitter, picks of a drive or a node, identifiers).
pub trait Rng: Send + Sync {
    fn next_u64(&self) -> u64;
    /// A number in `[0, 1)`.
    fn next_f64(&self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn fill_bytes(&self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }
}

/// A clock that stands still until a test moves it (deterministic time for the services that are handed a [`Clock`]).
#[derive(Debug)]
pub struct ManualClock {
    wall: parking_lot::Mutex<Timestamp>,
    base: Instant,
    elapsed: parking_lot::Mutex<std::time::Duration>,
}

impl ManualClock {
    /// A clock that reads `start` until it is advanced.
    pub fn at(start: Timestamp) -> Self {
        Self { wall: parking_lot::Mutex::new(start), base: Instant::now(), elapsed: parking_lot::Mutex::new(std::time::Duration::ZERO) }
    }

    /// Moves both clocks forward.
    pub fn advance(&self, by: std::time::Duration) {
        let mut wall = self.wall.lock();
        *wall = Timestamp(wall.0 + chrono::Duration::from_std(by).expect("an advance that a timestamp can hold"));
        *self.elapsed.lock() += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self.wall.lock()
    }
    fn monotonic(&self) -> Instant {
        self.base + *self.elapsed.lock()
    }
}

/// A random source that is the same on every run: a splitmix64 sequence from a seed (deterministic tests).
#[derive(Debug)]
pub struct SeededRng {
    state: std::sync::atomic::AtomicU64,
}

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        Self { state: std::sync::atomic::AtomicU64::new(seed) }
    }
}

impl Rng for SeededRng {
    fn next_u64(&self) -> u64 {
        let mut z = self.state.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// A read handle on a configuration: always the latest snapshot, replaced as a whole by the owner of the configuration.
#[derive(Debug)]
pub struct ConfigView<T> {
    receiver: tokio::sync::watch::Receiver<Arc<T>>,
}

impl<T> Clone for ConfigView<T> {
    fn clone(&self) -> Self {
        Self { receiver: self.receiver.clone() }
    }
}

impl<T> ConfigView<T> {
    /// The configuration as of now.
    pub fn snapshot(&self) -> Arc<T> {
        self.receiver.borrow().clone()
    }

    /// Waits until the configuration is replaced; false once its owner is gone.
    pub async fn changed(&mut self) -> bool {
        self.receiver.changed().await.is_ok()
    }

    /// A view that never changes (tests, and services that are given a fixed configuration).
    pub fn fixed(value: T) -> Self {
        ConfigPublisher::new(value).view()
    }
}

/// The owner side of a configuration: publishes a new snapshot, hands out views.
#[derive(Debug)]
pub struct ConfigPublisher<T> {
    sender: tokio::sync::watch::Sender<Arc<T>>,
    /// The view the publisher keeps for the holders of the owner (`&'static` handles are `Copy`).
    own_view: ConfigView<T>,
}

impl<T> ConfigPublisher<T> {
    pub fn new(value: T) -> Self {
        let (sender, receiver) = tokio::sync::watch::channel(Arc::new(value));
        Self { sender, own_view: ConfigView { receiver } }
    }

    /// Replaces the configuration; every view sees the new one from now on.
    pub fn publish(&self, value: T) {
        self.sender.send_replace(Arc::new(value));
    }

    pub fn view(&self) -> ConfigView<T> {
        self.own_view.clone()
    }

    /// The read handle of the publisher itself, by reference (a `&'static` publisher hands out a `Copy` handle).
    pub fn view_ref(&self) -> &ConfigView<T> {
        &self.own_view
    }
}

impl<T: Default> Default for ConfigPublisher<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// A setting that the process state owns and that is published as a snapshot on every change (DOS-106). The read side is
/// a [`ConfigView`] handed to the services that must not know the process state; the owner keeps the lock-style accessors
/// (`read`, `write`) of the `RwLock` the setting used to sit in, so that its writers (the boot code, the config applier and
/// the tests) are not rewritten. `new` is `const` (the cell sits in a `static` state); the publisher is built on first use.
pub struct SettingCell<T> {
    init: fn() -> T,
    cell: std::sync::OnceLock<ConfigPublisher<T>>,
    writers: parking_lot::Mutex<()>,
}

impl<T> SettingCell<T> {
    pub const fn new(init: fn() -> T) -> Self {
        Self { init, cell: std::sync::OnceLock::new(), writers: parking_lot::Mutex::new(()) }
    }

    fn publisher(&self) -> &ConfigPublisher<T> {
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

/// The snapshot a [`SettingCell::read`] hands out: derefs to the value; `clone()` copies the VALUE (as on the guard of a lock).
#[derive(Debug)]
pub struct SettingRead<T>(Arc<T>);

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

/// Edit access to a [`SettingCell`]; see [`SettingCell::write`].
pub struct SettingWrite<'a, T: Clone> {
    value: Option<T>,
    cell: &'a SettingCell<T>,
    _guard: parking_lot::MutexGuard<'a, ()>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_published_on_every_write_and_views_follow() {
        let cell: SettingCell<String> = SettingCell::new(|| "first".to_string());
        let view = cell.view();
        assert_eq!(*view.snapshot(), "first");
        *cell.write() = "second".to_string();
        assert_eq!(*view.snapshot(), "second");
        cell.update(|value| value.push_str("!"));
        assert_eq!(*cell.read(), "second!");
        assert_eq!(cell.read().clone(), "second!".to_string());
        cell.set("third".to_string());
        assert_eq!(*view.snapshot(), "third");
    }

    #[test]
    fn a_fixed_view_never_changes_and_the_system_clock_moves_forward() {
        let view = ConfigView::fixed(7u32);
        assert_eq!(*view.snapshot(), 7);
        let clock = SystemClock;
        assert!(clock.monotonic() <= clock.monotonic());
        let rng = FixedRng(5);
        assert_eq!(rng.next_u64(), 5);
        let mut bytes = [0u8; 3];
        rng.fill_bytes(&mut bytes);
        assert_eq!(bytes, [5, 0, 0]);
    }

    #[test]
    fn a_manual_clock_stands_still_until_it_is_advanced_and_a_seeded_rng_repeats() {
        let clock = ManualClock::at(Timestamp::from_unix(1_000, 0).expect("a valid time"));
        let (wall, mono) = (clock.now(), clock.monotonic());
        assert_eq!(clock.now(), wall);
        clock.advance(std::time::Duration::from_secs(30));
        assert_eq!(clock.now().unix(), 1_030);
        assert_eq!(clock.monotonic() - mono, std::time::Duration::from_secs(30));
        let (a, b) = (SeededRng::new(9), SeededRng::new(9));
        assert_eq!((a.next_u64(), a.next_u64()), (b.next_u64(), b.next_u64()));
        assert!((0.0..1.0).contains(&a.next_f64()));
    }

    /// A random source that always answers the same number (deterministic tests).
    struct FixedRng(u64);
    impl Rng for FixedRng {
        fn next_u64(&self) -> u64 {
            self.0
        }
    }
}
