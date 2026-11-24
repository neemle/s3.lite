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

    let outage = crate::batch_unavailable("the listing", Some(anyhow::anyhow!("the drives are gone"))).unwrap();
    assert!(matches!(Direction::Pull.judge(&live, &outage), Verdict::Stop), "an outage stops the attempt");
    let locked: Error = crate::ObjectLocked { bucket: "bucket".into(), object: "key".into(), ..Default::default() }.into();
    assert!(matches!(Direction::Pull.judge(&live, &locked), Verdict::Skip), "a locked version is left as it is");
    assert!(matches!(Direction::Push.judge(&live, &locked), Verdict::Fail));
    let precondition: Error = s3c::ErrorResponse { code: "PreconditionFailed".into(), ..Default::default() }.into();
    assert!(matches!(Direction::Push.judge(&live, &precondition), Verdict::Ignore), "the target has the object already");
    assert!(matches!(Direction::Pull.judge(&live, &precondition), Verdict::Fail));
    assert!(matches!(Direction::Pull.judge(&live, &failure(StorageError::FileNotFound)), Verdict::Ignore), "the object was deleted meanwhile");
    assert!(matches!(Direction::Push.judge(&live, &failure(StorageError::FileVersionNotFound)), Verdict::Ignore));
    assert!(matches!(Direction::Pull.judge(&live, &failure(StorageError::FaultyDisk)), Verdict::Fail));
    assert!(matches!(Direction::Push.judge(&ended, &failure(StorageError::FaultyDisk)), Verdict::Ignore), "an attempt that is over blames nobody");
}
