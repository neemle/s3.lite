//! The answers for the failures of the body stream of s3s, as the object layer meets them inside the I/O error of its reader.
use crate::errors::from_err;
use s3lite_ctx::Ctx;
use s3s::stream::aws_chunked_stream::AwsChunkedStreamError;
use s3s::stream::upload_stream::UploadStreamError;
use s3s::S3ErrorCode;

fn read_error(failure: impl std::error::Error + Send + Sync + 'static) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::other(failure))
}

#[test]
fn a_body_that_fails_its_checks_is_answered_as_aws_does() {
    let ctx = Ctx::background();
    let mismatch = from_err(&ctx, &read_error(UploadStreamError::Sha256Mismatch));
    assert_eq!((mismatch.code().as_str(), mismatch.status_code()), ("XAmzContentSHA256Mismatch", Some(http::StatusCode::BAD_REQUEST)));
    for (failure, status) in [(UploadStreamError::Incomplete, http::StatusCode::BAD_REQUEST), (UploadStreamError::LengthMismatch, http::StatusCode::BAD_REQUEST)] {
        let error = from_err(&ctx, &read_error(failure));
        assert_eq!((error.code(), error.status_code()), (&S3ErrorCode::IncompleteBody, Some(status)));
    }
    let underlying = from_err(&ctx, &read_error(UploadStreamError::Underlying(Box::new(std::io::Error::other("the connection broke")))));
    assert_eq!(underlying.code(), &S3ErrorCode::InternalError);
    let chunk = from_err(&ctx, &read_error(AwsChunkedStreamError::SignatureMismatch));
    assert_eq!(chunk.code(), &S3ErrorCode::SignatureDoesNotMatch);
}
