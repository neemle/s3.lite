use crate::{BatchJobInfo, BatchJobInfoRef};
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
