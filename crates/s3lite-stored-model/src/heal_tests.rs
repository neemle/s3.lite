use crate::heal::{HealProgress, HealRecordError, StoredInstant};

#[test]
fn a_new_progress_starts_at_the_zero_time_with_nothing_done() {
    let progress = HealProgress::default();
    assert_eq!(
        progress.started,
        StoredInstant {
            seconds: -62_135_596_800,
            nanos: 0
        }
    );
    assert_eq!(progress.last_update, progress.started);
    assert_eq!(progress.items_healed, 0);
    assert!(!progress.finished);
}

#[test]
fn the_errors_of_a_heal_record_say_what_is_wrong() {
    assert_eq!(HealRecordError::Unreadable("short".to_string()).to_string(), "short");
    let instant = StoredInstant {
        seconds: 5,
        nanos: 4_000_000_000,
    };
    assert_eq!(
        HealRecordError::InvalidInstant(instant).to_string(),
        "invalid time: 5 s 4000000000 ns"
    );
}
