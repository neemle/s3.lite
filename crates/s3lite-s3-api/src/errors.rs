//! Error mapping: our API error table onto `s3s::S3Error` (code, message, HTTP status, request id).
use s3lite_types::reloc::api_errors::{APIErrorCode, ERROR_CODES, ERR_CONTENT_SHA256_MISMATCH};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{ErrorCodeMapExt, to_api_error};
use s3lite_services::internal::logger;
use s3lite_types::reloc::api_errors::APIError;
use s3s::stream::aws_chunked_stream::AwsChunkedStreamError;
use s3s::stream::upload_stream::UploadStreamError;
use s3s::{S3Error, S3ErrorCode};

pub(crate) fn from_api(api: APIError) -> S3Error {
    let code = S3ErrorCode::from_bytes(api.code.as_bytes()).unwrap_or(S3ErrorCode::InternalError);
    let mut error = S3Error::with_message(code, api.description);
    http::StatusCode::from_u16(api.http_status_code as u16).into_iter().for_each(|status| error.set_status_code(status));
    error
}

pub(crate) fn from_code(code: APIErrorCode) -> S3Error {
    from_api(ERROR_CODES.to_api_err(code))
}

/// The table entry of `code` worded with the region of the site where the table does (a malformed authorization header
/// names the expected region).
pub(crate) fn from_code_in(region: &str, code: APIErrorCode) -> S3Error {
    from_api(ERROR_CODES.to_api_err_with_region(code, None, region))
}

/// An error of the object layer or of a helper, mapped through the table; the request id of `ctx` goes into the document.
pub(crate) fn from_err(ctx: &Ctx, err: &anyhow::Error) -> S3Error {
    let mut error = match (chunked_failure(err), upload_failure(err)) {
        (Some(failure), _) => from_chunked(failure),
        (None, Some(UploadStreamError::Sha256Mismatch)) => from_code(ERR_CONTENT_SHA256_MISMATCH),
        (None, Some(failure)) => from_upload(failure),
        (None, None) => from_api(to_api_error(ctx, err)),
    };
    error.set_request_id(logger::request_info(ctx).request_id.clone());
    error
}

/// A status that has no S3 error code of its own (304 / 412 of the conditional requests).
pub(crate) fn status_only(name: &str, status: http::StatusCode) -> S3Error {
    let code = S3ErrorCode::from_bytes(name.as_bytes()).unwrap_or(S3ErrorCode::InternalError);
    let mut error = S3Error::with_message(code, "");
    error.set_status_code(status);
    error
}

/// An error of the body stream of s3s that travels inside the I/O error of the body reader the object layer reads.
fn stream_failure<T: std::error::Error + 'static>(err: &anyhow::Error) -> Option<&T> {
    err.chain().find_map(|cause| {
        let io = cause.downcast_ref::<std::io::Error>();
        cause.downcast_ref::<T>().or_else(|| io?.get_ref()?.downcast_ref::<T>())
    })
}

/// The decoder of an aws-chunked body that failed while the object layer read the stream (bad chunk signature, a short
/// body, a decoded length that does not fit).
fn chunked_failure(err: &anyhow::Error) -> Option<&AwsChunkedStreamError> {
    stream_failure(err)
}

/// The check of a plain body against what its request declared (the SHA-256 of the payload, the length) that failed while the
/// object layer read the stream.
fn upload_failure(err: &anyhow::Error) -> Option<&UploadStreamError> {
    stream_failure(err)
}

fn from_upload(failure: &UploadStreamError) -> S3Error {
    from_stream(failure.to_s3_error_code(), failure.to_string())
}

fn from_chunked(failure: &AwsChunkedStreamError) -> S3Error {
    from_stream(failure.to_s3_error_code(), failure.to_string())
}

/// The error of a body stream: the code s3s gives it, with the status of that code.
fn from_stream(code: S3ErrorCode, text: String) -> S3Error {
    let mut error = S3Error::with_message(code.clone(), text);
    code.status_code().into_iter().for_each(|status| error.set_status_code(status));
    error
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod stream_tests;
