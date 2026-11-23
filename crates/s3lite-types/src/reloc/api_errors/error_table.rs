use super::{APIError, APIErrorCode, ErrorCodeMap};
use std::collections::HashMap;
use std::sync::LazyLock;
use super::error_table_from_invalid_copy_dest::insert_from_invalid_copy_dest;
use super::error_table_from_no_such_upload::insert_from_no_such_upload;
use super::error_table_from_max_versions_exceeded::insert_from_max_versions_exceeded;
use super::error_table_from_object_restore_already_in_progress::insert_from_object_restore_already_in_progress;
use super::error_table_from_request_body_parse::insert_from_request_body_parse;
use super::error_table_from_admin_no_such_quota_configuration::insert_from_admin_no_such_quota_configuration;
use super::error_table_from_invalid_file_header_info::insert_from_invalid_file_header_info;
use super::error_table_from_parse_expected_left_paren_value_constructor::insert_from_parse_expected_left_paren_value_constructor;
use super::error_table_from_lambda_arn_invalid::insert_from_lambda_arn_invalid;

// error code to APIError structure, these fields carry respective
// descriptions for all the error responses.
pub static ERROR_CODES: LazyLock<ErrorCodeMap> = LazyLock::new(|| {
    let mut errors: HashMap<APIErrorCode, APIError> = HashMap::new();
    insert_from_invalid_copy_dest(&mut errors);
    insert_from_no_such_upload(&mut errors);
    insert_from_max_versions_exceeded(&mut errors);
    insert_from_object_restore_already_in_progress(&mut errors);
    insert_from_request_body_parse(&mut errors);
    insert_from_admin_no_such_quota_configuration(&mut errors);
    insert_from_invalid_file_header_info(&mut errors);
    insert_from_parse_expected_left_paren_value_constructor(&mut errors);
    insert_from_lambda_arn_invalid(&mut errors);
    ErrorCodeMap(errors)
});
