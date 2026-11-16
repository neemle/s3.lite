//! `errors::OwnedErr` / `Shared::wrap` (the copy `toAPIErrorCode` takes first) keep a typed failure that travels as an
//! `errkit::Shared` (the payload of the `io::Error` of an `AsyncRead` chain, see `Shared::into_io`): a copy that flattened
//! it to text made `has(.., SignatureMismatch)` fail and a bad chunk signature answer 500 instead of 403.
use s3lite_errkit::{find, has, Shared};
use s3lite_gostd::vendor::errors::OwnedErr;

#[derive(Debug, PartialEq, thiserror::Error)]
enum Typed {
    #[error("typed failure")]
    Failure,
}

fn io_chain() -> anyhow::Error {
    anyhow::Error::from(Shared::into_io(anyhow::Error::new(Typed::Failure)))
}

#[test]
fn copy_of_an_io_error_with_a_shared_payload_stays_typed() {
    let err = io_chain();
    assert!(has(&err, &Typed::Failure));
    let copy = OwnedErr(&err);
    assert!(has(&copy, &Typed::Failure), "the copy lost the typed error: {copy:?}");
    assert_eq!(copy.to_string(), "typed failure");
}

#[test]
fn copy_of_a_shared_error_stays_typed() {
    let err = Shared::new(anyhow::Error::new(Typed::Failure)).error();
    let copy = OwnedErr(&err);
    assert!(has(&copy, &Typed::Failure), "the copy lost the typed error: {copy:?}");
    assert!(find::<_, Shared>(&copy).is_some());
}

#[test]
fn copy_keeps_the_io_kind_of_the_shared_failure() {
    let inner = anyhow::Error::from(std::io::Error::new(std::io::ErrorKind::TimedOut, "slow"));
    let err = anyhow::Error::from(Shared::into_io(inner));
    let copy = OwnedErr(&err);
    assert!(s3lite_errkit::has_io_kind(&copy, std::io::ErrorKind::TimedOut));
}

#[test]
fn copy_of_a_plain_io_error_still_keeps_kind_and_message() {
    let err = anyhow::Error::from(std::io::Error::new(std::io::ErrorKind::NotFound, "gone"));
    let copy = OwnedErr(&err);
    assert!(s3lite_errkit::has_io_kind(&copy, std::io::ErrorKind::NotFound));
    assert_eq!(copy.to_string(), "gone");
}
