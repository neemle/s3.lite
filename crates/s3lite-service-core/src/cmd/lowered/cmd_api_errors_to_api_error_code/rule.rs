use s3lite_types::reloc::api_errors::APIErrorCode;
use crate::cmd::lowered::cmd_api_errors_to_api_error_code::error_probe::ErrorProbe;

// A row of an error classification table: the first row whose `matches` accepts the probe decides the code.
pub struct Rule {
    pub matches: fn(&ErrorProbe) -> bool,
    pub code: APIErrorCode,
}
