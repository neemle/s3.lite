use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::system_clock::SystemClock;
use crate::hubs::runtime::rng::Rng;
use crate::hubs::runtime::manual_clock::ManualClock;
use crate::hubs::runtime::seeded_rng::SeededRng;
use crate::hubs::runtime::config_view::ConfigView;
use crate::hubs::runtime::setting_cell::SettingCell;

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
