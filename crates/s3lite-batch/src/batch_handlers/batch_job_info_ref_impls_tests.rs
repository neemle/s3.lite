use crate::{BatchJobInfo, BatchJobInfoRef, BatchJobRequest};
use crate::batch_objects_tests::BatchObjects;
use s3lite_ctx::Ctx;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn the_progress_is_never_handed_out_to_two_writers_at_once() {
    let progress = BatchJobInfoRef::new(BatchJobInfo::default());
    let mut first = progress.write();
    let (entered, second_writer) = mpsc::channel();
    let second = progress.clone();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            second.write().objects += 1;
            entered.send(()).unwrap();
        });
        let blocked = second_writer.recv_timeout(Duration::from_millis(500)).is_err();
        first.objects += 1;
        drop(first);
        assert!(blocked, "a second writer got the progress while the first one held it");
    });
    assert_eq!(progress.snapshot().objects, 2);
}

#[tokio::test]
async fn a_job_of_no_known_kind_persists_no_report() {
    let progress = BatchJobInfoRef::new(BatchJobInfo::default());
    let store = BatchObjects::default();

    let saved = progress.update_after(&Ctx::background(), &store, Duration::ZERO, &BatchJobRequest::default()).await;

    assert!(saved.is_err());
    assert!(store.write_paths.lock().unwrap().is_empty(), "nothing was written");
}
