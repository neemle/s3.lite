use super::*;
use s3lite_types::cmd::StorageError;

fn failure(source: StorageError) -> Error {
    Error::new(source)
}

#[test]
fn a_failed_copy_is_judged_by_the_direction_and_by_what_ended_the_attempt() {
    let live = Ctx::background();
    let ended = Ctx::background().child();
    ended.cancel();

    assert!(matches!(Direction::Pull.judge(&live, &failure(StorageError::FileNotFound)), Verdict::Ignore), "the object was deleted meanwhile");
    assert!(matches!(Direction::Push.judge(&live, &failure(StorageError::FileVersionNotFound)), Verdict::Ignore));
    assert!(matches!(Direction::Pull.judge(&live, &failure(StorageError::FaultyDisk)), Verdict::Fail));
    assert!(matches!(Direction::Push.judge(&ended, &failure(StorageError::FaultyDisk)), Verdict::Ignore), "an attempt that is over blames nobody");
}
