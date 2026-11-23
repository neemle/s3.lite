//! A failure of the aws-chunked decoders reaches the API layer inside an `AsyncRead` error (`Shared::into_io`) and
//! through the object layer; `toAPIErrorCode` must still see the typed error. Found by the live smoke
//! (scripts/smoke/chunked_cases.py): a bad chunk signature answered 500 InternalError instead of 403 because the typed
//! copy `toAPIErrorCode` takes first flattened the `Shared` payload to its text.
use s3lite_ctx::Ctx;
use s3lite_errkit::Shared;
use s3lite_kernel::internal::ioutil::HardLimitError;
use anyhow::anyhow;
use s3lite_service_core::cmd::{to_api_error, to_api_error_code};
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_ADMIN_INVALID_ARGUMENT, ERR_ADMIN_NO_SUCH_POLICY, ERR_ADMIN_NO_SUCH_USER,
    ERR_ENTITY_TOO_LARGE, ERR_EXCESS_DATA, ERR_SIGNATURE_DOES_NOT_MATCH,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_types::domain::types::{IamError, RequestError};

fn as_read_error(err: anyhow::Error) -> anyhow::Error {
    anyhow::Error::from(Shared::into_io(err))
}

#[test]
fn bad_chunk_signature_from_a_reader_is_signature_does_not_match() {
    let error = as_read_error(RequestError::SignatureMismatch.into());
    assert_eq!(to_api_error_code(&Ctx::background(), &error), ERR_SIGNATURE_DOES_NOT_MATCH);
    assert_eq!(to_api_error(&Ctx::background(), &error).code, "SignatureDoesNotMatch");
}

#[test]
fn shared_error_itself_maps_like_the_original() {
    let err = Shared::new(RequestError::SignatureMismatch.into()).error();
    assert_eq!(to_api_error_code(&Ctx::background(), &err), ERR_SIGNATURE_DOES_NOT_MATCH);
}

#[test]
fn decoded_length_overread_from_a_reader_is_excess_data() {
    let error = as_read_error(HardLimitError::Overread.into());
    assert_eq!(to_api_error_code(&Ctx::background(), &error), ERR_EXCESS_DATA);
}

// The copy `toAPIErrorCode` used to take kept registered types only: a plain typed error that was not registered became 500.
#[test]
fn plain_typed_errors_keep_their_api_code() {
    let ctx = Ctx::background();
    let cases: Vec<(anyhow::Error, APIErrorCode)> = vec![
        (RequestError::SignatureMismatch.into(), ERR_SIGNATURE_DOES_NOT_MATCH),
        (RequestError::InvalidArgument.into(), ERR_ADMIN_INVALID_ARGUMENT),
        (RequestError::DataTooLarge.into(), ERR_ENTITY_TOO_LARGE),
        (IamError::NoSuchUser.into(), ERR_ADMIN_NO_SUCH_USER),
        (IamError::NoSuchPolicy.into(), ERR_ADMIN_NO_SUCH_POLICY),
        (HardLimitError::Overread.into(), ERR_EXCESS_DATA),
        (anyhow::Error::from(std::io::Error::other(HardLimitError::Overread)), ERR_EXCESS_DATA),
        (anyhow::Error::from(std::io::Error::other(RequestError::SignatureMismatch)), ERR_SIGNATURE_DOES_NOT_MATCH),
        (anyhow::Error::new(IamError::NoSuchUser).context("while loading"), ERR_ADMIN_NO_SUCH_USER),
    ];
    for (err, want) in cases {
        assert_eq!(to_api_error_code(&ctx, &err), want, "{err:?}");
    }
}

#[test]
fn hard_limit_reader_overread_is_typed_all_the_way_to_excess_data() {
    use std::io::Read;
    let mut test_hard_limit_reader = s3lite_kernel::internal::ioutil::hard_limit_reader(Box::new(std::io::Cursor::new(vec![7u8; 10])), 5);
    let mut buffer = [0u8; 64];
    let err = loop {
        match test_hard_limit_reader.read(&mut buffer) {
            Ok(0) => panic!("the overread must fail"),
            Ok(_) => continue,
            Err(error) => break anyhow::Error::from(error),
        }
    };
    assert_eq!(to_api_error_code(&Ctx::background(), &err), ERR_EXCESS_DATA);
}
