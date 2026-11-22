
use s3lite_types::reloc::api_errors::APIError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::Error;
use s3lite_types::reloc::api_errors::ErrorCodeMap;
// The lookups of the `errorCodes` table (the table and its pure lookup live in s3lite-types). They name no region: a
// caller that answers a malformed authorization header with the expected region calls `ToAPIErrWithRegion` itself.
pub trait ErrorCodeMapExt {
    fn to_api_err_with_err(&self, err_code: APIErrorCode, err: Option<&Error>) -> APIError;
    fn to_api_err(&self, err_code: APIErrorCode) -> APIError;
}

impl ErrorCodeMapExt for ErrorCodeMap {
    fn to_api_err_with_err(&self, err_code: APIErrorCode, err: Option<&Error>) -> APIError {
        self.to_api_err_with_region(err_code, err, "")
    }

    fn to_api_err(&self, err_code: APIErrorCode) -> APIError {
        self.to_api_err_with_err(err_code, None)
    }
}
