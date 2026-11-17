//! Error mapping: our API error table onto `s3s::S3Error` (code, message, HTTP status, request id).
use s3lite_types::reloc::api_errors::{APIErrorCode, errorCodes};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{errorCodeMapExt, toAPIError};
use s3lite_services::internal::logger;
use s3lite_types::reloc::api_errors::APIError;
use s3s::stream::aws_chunked_stream::AwsChunkedStreamError;
use s3s::{S3Error, S3ErrorCode};

pub(crate) fn from_api(api: APIError) -> S3Error {
    let code = S3ErrorCode::from_bytes(api.Code.as_bytes()).unwrap_or(S3ErrorCode::InternalError);
    let mut e = S3Error::with_message(code, api.Description);
    if let Ok(status) = http::StatusCode::from_u16(api.HTTPStatusCode as u16) {
        e.set_status_code(status);
    }
    e
}

pub(crate) fn from_code(code: APIErrorCode) -> S3Error {
    from_api(errorCodes.ToAPIErr(code))
}

/// The table entry of `code` worded with the region of the site where the table does (a malformed authorization header
/// names the expected region).
pub(crate) fn from_code_in(region: &str, code: APIErrorCode) -> S3Error {
    from_api(errorCodes.ToAPIErrWithRegion(code, None, region))
}

/// An error of the object layer or of a helper, mapped through the table; the request id of `ctx` goes into the document.
pub(crate) fn from_err(ctx: &Ctx, err: &anyhow::Error) -> S3Error {
    let mut e = match chunked_failure(err) {
        Some(failure) => from_chunked(failure),
        None => from_api(toAPIError(ctx, err)),
    };
    if let Some(info) = logger::GetReqInfo(ctx) {
        e.set_request_id(info.RequestID.clone());
    }
    e
}

/// A status that has no S3 error code of its own (304 / 412 of the conditional requests).
pub(crate) fn status_only(name: &str, status: http::StatusCode) -> S3Error {
    let code = S3ErrorCode::from_bytes(name.as_bytes()).unwrap_or(S3ErrorCode::InternalError);
    let mut e = S3Error::with_message(code, "");
    e.set_status_code(status);
    e
}

/// The decoder of an aws-chunked body that failed while the object layer read the stream (bad chunk signature, a short
/// body, a decoded length that does not fit): it travels inside the I/O error of the body reader.
fn chunked_failure(err: &anyhow::Error) -> Option<&AwsChunkedStreamError> {
    err.chain().find_map(|e| {
        let io = e.downcast_ref::<std::io::Error>();
        e.downcast_ref::<AwsChunkedStreamError>().or_else(|| io?.get_ref()?.downcast_ref::<AwsChunkedStreamError>())
    })
}

fn from_chunked(failure: &AwsChunkedStreamError) -> S3Error {
    let code = failure.to_s3_error_code();
    let mut e = S3Error::with_message(code.clone(), failure.to_string());
    if let Some(status) = code.status_code() {
        e.set_status_code(status);
    }
    e
}
