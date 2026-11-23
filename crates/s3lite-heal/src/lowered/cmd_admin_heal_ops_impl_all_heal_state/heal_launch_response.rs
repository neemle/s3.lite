use s3lite_types::reloc::api_errors::APIError;

// What launching a heal sequence answers: the response body, the API error and the error message.
pub(crate) type HealLaunchResponse = (Vec<u8>, APIError, String);
