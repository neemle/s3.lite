use s3lite_ports::cmd::HealingTracker;
use s3lite_stored_model::{HealProgress, StoredInstant};

/// A progress with a different value in every member, so that no member can stand in for another.
pub(super) fn busy() -> HealProgress {
    HealProgress {
        drive_id: "5f477be4-eeea-4955-887f-64a31c7084ff".to_string(),
        pool_index: 1,
        set_index: -2,
        drive_index: 3,
        path: "/mnt/disk-4".to_string(),
        endpoint: "https://node4.example:9000/mnt/disk-4".to_string(),
        started: StoredInstant {
            seconds: 1_760_000_000,
            nanos: 123_456_789,
        },
        last_update: StoredInstant {
            seconds: 1_760_000_500,
            nanos: 5,
        },
        objects_total_count: 6,
        objects_total_size: 7_000_000_000_000,
        items_healed: 8,
        items_failed: 9,
        items_skipped: 10,
        bytes_done: u64::MAX,
        bytes_failed: 12,
        bytes_skipped: 13,
        bucket: "photos".to_string(),
        object: "winter/\u{1f3d4}.png".to_string(),
        resume_items_healed: 14,
        resume_items_failed: 15,
        resume_items_skipped: 16,
        resume_bytes_done: 17,
        resume_bytes_failed: 18,
        resume_bytes_skipped: 19,
        queued_buckets: vec!["videos".to_string(), "logs".to_string()],
        healed_buckets: vec!["photos".to_string()],
        heal_id: "replace-disk-4".to_string(),
        retry_attempts: 20,
        finished: true,
    }
}

/// The oracle: the tracker of the original design, filled from a progress.
pub(super) fn tracker_of(progress: &HealProgress) -> HealingTracker {
    let mut tracker = HealingTracker::default();
    tracker.restore_progress(progress.clone()).unwrap();
    tracker
}

/// The record map with one member.
pub(super) fn single(name: &str, value: &[u8]) -> Vec<u8> {
    let mut record = s3lite_msgp::append_string(s3lite_msgp::append_map_header(Vec::new(), 1), name);
    record.extend_from_slice(value);
    record
}
