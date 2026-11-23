use crate::cmd::lowered::ErrorCodeMapExt;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::reloc::api_errors::APIError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_types::reloc::api_errors::APIErrorResponse;
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_types::reloc::api_errors::ERR_INTERNAL_ERROR;
use crate::internal::logger;
use s3lite_ctx::Ctx;









// getAPIError provides API Error for input API error code.
pub fn get_api_error(code: APIErrorCode) -> APIError {
    if let Some(api_err) = ERROR_CODES.get(&code) {
        return api_err.clone();
    }
    ERROR_CODES.to_api_err(ERR_INTERNAL_ERROR)
}

// getAPIErrorResponse gets in standard error and resource value and
// provides a encodable populated response values
pub fn get_api_error_response(ctx: &Ctx, error: APIError, resource: &str, request_id: &str, host_id: &str) -> APIErrorResponse {
    let req_info = logger::request_info(ctx);
    APIErrorResponse {
        code: error.code.clone(),
        message: error.description.clone(),
        bucket_name: req_info.bucket_name.get(),
        key: req_info.object_name.get(),
        resource: resource.to_string(),
        region: req_info.site_region.clone(),
        request_id: request_id.to_string(),
        host_id: host_id.to_string(),
        actual_object_size: error.object_size.clone(),
        range_requested: error.range_requested.clone(),
        ..Default::default()
    }
}
