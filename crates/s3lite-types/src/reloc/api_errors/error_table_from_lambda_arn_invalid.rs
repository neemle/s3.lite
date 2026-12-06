use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ADD_USER_VALID_UTF, ERR_ADMIN_INVALID_GROUP_NAME,
    ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME, ERR_ADMIN_LDAP_NOT_ENABLED, ERR_INVALID_ATTRIBUTE_NAME,
    ERR_LAMBDA_ARN_INVALID, ERR_LAMBDA_ARN_NOT_FOUND, ERR_POLICY_ALREADY_ATTACHED,
    ERR_POLICY_NOT_ATTACHED, http_status,
};

pub(super) fn insert_from_lambda_arn_invalid(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_LAMBDA_ARN_INVALID, APIError {
        code: "LambdaARNInvalid".to_string(),
        description: "The specified lambda ARN is invalid".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LAMBDA_ARN_NOT_FOUND, APIError {
        code: "LambdaARNNotFound".to_string(),
        description: "The specified lambda ARN does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_ALREADY_ATTACHED, APIError {
        code: error_code("PolicyAlreadyAttached"),
        description: "The specified policy is already attached.".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_NOT_ATTACHED, APIError {
        code: error_code("PolicyNotAttached"),
        description: "The specified policy is not found.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ATTRIBUTE_NAME, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid attribute name specified.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_LDAP_NOT_ENABLED, APIError {
        code: error_code("LDAPNotEnabled"),
        description: "LDAP is not enabled. LDAP must be enabled to make LDAP requests.".to_string(),
        http_status_code: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME, APIError {
        code: error_code("LDAPExpectedLoginName"),
        description: "Expected LDAP short username but was given full DN.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_GROUP_NAME, APIError {
        code: error_code("InvalidGroupName"),
        description: "The group name is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADD_USER_VALID_UTF, APIError {
        code: error_code("InvalidUTF"),
        description: "Invalid UTF-8 character detected.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
