//! A failure of the aws-chunked decoders reaches the API layer inside an `AsyncRead` error (`Shared::into_io`) and
//! through the object layer; `toAPIErrorCode` must still see the typed error. Found by the live smoke
//! (scripts/smoke/chunked_cases.py): a bad chunk signature answered 500 InternalError instead of 403 because the typed
//! copy `toAPIErrorCode` takes first flattened the `Shared` payload to its text.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_errkit::Shared;
use s3lite_kernel::internal::ioutil::HardLimitError;
use s3lite_services::cmd::*;
use s3lite_types::domain::types::{IamError, RequestError};

fn as_read_error(err: anyhow::Error) -> anyhow::Error {
    anyhow::Error::from(Shared::into_io(err))
}

#[test]
fn bad_chunk_signature_from_a_reader_is_signature_does_not_match() {
    let err = as_read_error(RequestError::SignatureMismatch.into());
    assert_eq!(toAPIErrorCode(&Ctx::background(), &err), ErrSignatureDoesNotMatch);
    assert_eq!(toAPIError(&Ctx::background(), &err).Code, "SignatureDoesNotMatch");
}

#[test]
fn shared_error_itself_maps_like_the_original() {
    let err = Shared::new(RequestError::SignatureMismatch.into()).error();
    assert_eq!(toAPIErrorCode(&Ctx::background(), &err), ErrSignatureDoesNotMatch);
}

#[test]
fn decoded_length_overread_from_a_reader_is_excess_data() {
    let err = as_read_error(HardLimitError::Overread.into());
    assert_eq!(toAPIErrorCode(&Ctx::background(), &err), ErrExcessData);
}

#[test]
fn malformed_chunk_encoding_from_a_reader_is_a_client_error() {
    let err = as_read_error(ChunkedError::MalformedEncoding.into());
    let api = toAPIError(&Ctx::background(), &err);
    assert_eq!((api.Code.as_str(), api.HTTPStatusCode), ("BadRequest", 400));
}

// The copy `toAPIErrorCode` used to take kept registered types only: a plain typed error that was not registered became 500.
#[test]
fn plain_typed_errors_keep_their_api_code() {
    let ctx = Ctx::background();
    let cases: Vec<(anyhow::Error, APIErrorCode)> = vec![
        (RequestError::SignatureMismatch.into(), ErrSignatureDoesNotMatch),
        (RequestError::InvalidArgument.into(), ErrAdminInvalidArgument),
        (RequestError::DataTooLarge.into(), ErrEntityTooLarge),
        (IamError::NoSuchUser.into(), ErrAdminNoSuchUser),
        (IamError::NoSuchPolicy.into(), ErrAdminNoSuchPolicy),
        (HardLimitError::Overread.into(), ErrExcessData),
        (anyhow::Error::from(std::io::Error::other(HardLimitError::Overread)), ErrExcessData),
        (anyhow::Error::from(std::io::Error::other(RequestError::SignatureMismatch)), ErrSignatureDoesNotMatch),
        (anyhow::Error::new(IamError::NoSuchUser).context("while loading"), ErrAdminNoSuchUser),
    ];
    for (err, want) in cases {
        assert_eq!(toAPIErrorCode(&ctx, &err), want, "{err:?}");
    }
}

#[test]
fn hard_limit_reader_overread_is_typed_all_the_way_to_excess_data() {
    use std::io::Read;
    let mut r = s3lite_kernel::internal::ioutil::HardLimitReader(Box::new(std::io::Cursor::new(vec![7u8; 10])), 5);
    let mut buf = [0u8; 64];
    let err = loop {
        match r.read(&mut buf) {
            Ok(0) => panic!("the overread must fail"),
            Ok(_) => continue,
            Err(e) => break anyhow::Error::from(e),
        }
    };
    assert_eq!(toAPIErrorCode(&Ctx::background(), &err), ErrExcessData);
}
