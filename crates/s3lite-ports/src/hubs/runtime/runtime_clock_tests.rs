use crate::hubs::runtime::clock::Clock;
use s3lite_time::Timestamp;
use crate::hubs::runtime::SystemClock;
use crate::hubs::runtime::Rng;
use crate::hubs::runtime::ManualClock;
use crate::hubs::runtime::SeededRng;
use crate::hubs::runtime::ConfigView;
use crate::hubs::runtime::SettingCell;
use crate::hubs::runtime::ConfigPublisher;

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

#[test]
fn the_views_by_reference_follow_the_setting_and_the_publisher() {
    let cell: SettingCell<u32> = SettingCell::new(|| 1);
    assert_eq!(*cell.view_ref().snapshot(), 1);
    cell.set(2);
    assert_eq!(*cell.view_ref().snapshot(), 2);
    let publisher = ConfigPublisher::new(10_u32);
    publisher.publish(11);
    assert_eq!(*publisher.view_ref().snapshot(), 11);
}

#[test]
fn an_edit_of_a_setting_reads_the_value_it_edits_and_publishes_it_when_it_ends() {
    let cell: SettingCell<Vec<u32>> = SettingCell::new(Vec::new);
    let mut edit = cell.write();
    assert!(edit.is_empty(), "the edit starts from the current value");
    edit.push(7);
    drop(edit);
    assert_eq!(*cell.read(), vec![7]);
}

#[test]
fn the_system_clock_tells_the_time_of_the_system() {
    let before = Timestamp::now();
    let now = SystemClock.now();
    assert!(now >= before, "the clock does not run backwards");
}

#[tokio::test]
async fn a_config_view_notices_updates_and_reports_that_the_publisher_ended() {
    let publisher = ConfigPublisher::<Vec<String>>::default();
    let mut view = publisher.view().clone();
    let original = view.snapshot();
    publisher.publish(vec!["archive".into()]);
    assert!(view.changed().await);
    assert_eq!(*view.snapshot(), ["archive"]);
    assert!(original.is_empty());
    drop(publisher);
    assert!(!view.changed().await);
}

#[test]
fn a_setting_snapshot_outlives_an_edit_to_the_cell() {
    let cell = SettingCell::<String>::default();
    assert_eq!(format!("{cell:?}"), "SettingCell(\"\")");
    let before = cell.read().into_arc();
    cell.set("archive".into());
    assert_eq!(before.as_str(), "");
    assert_eq!(cell.read().into_arc().as_str(), "archive");
}
