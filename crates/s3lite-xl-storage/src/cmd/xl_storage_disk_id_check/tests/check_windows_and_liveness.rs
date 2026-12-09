use super::*;

#[test]
fn the_check_windows_shrink_with_the_drive_deadline() {
    let seconds = Duration::from_secs;
    assert_eq!(clamp_to_timeout(seconds(15), seconds(30)), seconds(15), "a long deadline leaves the window alone");
    assert_eq!(clamp_to_timeout(seconds(15), seconds(10)), seconds(9), "a short one takes a second off itself");
    assert_eq!(clamp_to_timeout(seconds(5), seconds(1)), seconds(1), "but never to nothing");
    assert_eq!(clamp_to_timeout(seconds(5), Duration::from_millis(1)), Duration::from_millis(1));
}

#[tokio::test]
async fn errors_are_counted_as_availability_or_timeout_errors_by_what_they_are() {
    let fixture = fixture("errors", 30_000, false);
    let disk = fixture.disk.clone();
    let counted = |error: Error| {
        disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, Some(&error));
        (disk.total_errs_availability.load(Ordering::SeqCst), disk.total_errs_timeout.load(Ordering::SeqCst))
    };
    assert_eq!(counted(StorageError::FileNotFound.into()), (0, 0), "a missing file is no sign of a bad drive");
    assert_eq!(counted(StorageError::FaultyDisk.into()), (1, 0));
    assert_eq!(counted(StorageError::FaultyRemoteDisk.into()), (2, 0));
    assert_eq!(counted(anyhow!("context deadline exceeded")), (3, 1));
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, None);
    assert_eq!(disk.api_calls[StorageMetric::ReadAll as usize].load(Ordering::SeqCst), 5);
}

#[test]
fn metric_names_follow_the_order_of_the_metrics() {
    assert_eq!(STORAGE_METRIC_NAMES.len(), STORAGE_METRIC_COUNT);
    assert_eq!(StorageMetric::MakeVolBulk.name(), "MakeVolBulk");
    assert_eq!(StorageMetric::ReadXL.name(), "ReadXL");
    assert_eq!(StorageMetric::DeleteAbandonedParts.name(), "DeleteAbandonedParts");
    assert_eq!(StorageMetric::ReadParts.name(), "ReadParts");
    assert_eq!(StorageMetric::ReadParts as usize, STORAGE_METRIC_COUNT - 1);
}

#[test]
fn readers_and_writers_of_a_tracked_call_mark_the_drive_alive_on_progress_only() {
    use std::io::{Read, Write};

    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    let plain = Ctx::background();

    let read = |ctx: &Ctx, answer: Answer| {
        let _amount = disk_health_reader(ctx, DriveReader { answer }).read(&mut [0u8; 4]).unwrap();
    };
    assert!(marked(&tracker, &|| read(&tracked, Answer::Bytes)));
    assert!(!marked(&tracker, &|| read(&tracked, Answer::Short)), "the end of the file is no progress");
    assert!(!marked(&tracker, &|| read(&plain, Answer::Bytes)), "a call of a drive nobody tracks marks nothing");

    let full_write = |ctx: &Ctx| disk_health_writer(ctx, DriveWriter { answer: Answer::Bytes }).write_all(b"data").unwrap();
    assert!(marked(&tracker, &|| { full_write(&tracked); }));
    assert!(!marked(&tracker, &|| {
        let _amount = disk_health_writer(&tracked, DriveWriter { answer: Answer::Short }).write(b"data").unwrap();
    }), "a short write is no progress");
    assert!(!marked(&tracker, &|| { full_write(&plain); }), "a call of a drive nobody tracks marks nothing");
    disk_health_writer(&tracked, DriveWriter { answer: Answer::Bytes }).flush().unwrap();
}

#[test]
fn a_failed_tracked_read_or_write_propagates_the_error_without_marking_the_drive_alive() {
    use std::io::{Read, Write};

    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    assert!(!marked(&tracker, &|| {
        let error = disk_health_reader(&tracked, DriveReader { answer: Answer::Failure }).read(&mut [0u8; 4]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }), "a read that never returned a byte is no sign of life");
    assert!(!marked(&tracker, &|| {
        let error = disk_health_writer(&tracked, DriveWriter { answer: Answer::Failure }).write(b"data").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }), "a write that never returned a byte is no sign of life");
}

#[test]
fn a_health_check_that_is_ok_or_ends_at_the_end_of_the_file_marks_the_drive_alive() {
    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    let plain = Ctx::background();
    assert!(marked(&tracker, &|| disk_health_check_ok(&tracked, None)));
    let end: Error = std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into();
    assert!(marked(&tracker, &|| disk_health_check_ok(&tracked, Some(&end))));
    assert!(!marked(&tracker, &|| disk_health_check_ok(&tracked, Some(&anyhow!("a failure")))));
    assert!(!marked(&tracker, &|| disk_health_check_ok(&plain, None)));
}
