use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ADMIN_BUCKET_QUOTA_EXCEEDED, ERR_ADMIN_CONFIG_BAD_JSON,
    ERR_ADMIN_CONFIG_DUPLICATE_KEYS, ERR_ADMIN_CONFIG_ENV_OVERRIDDEN,
    ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS, ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST,
    ERR_ADMIN_CONFIG_INVALID_IDP_TYPE, ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME,
    ERR_ADMIN_CONFIG_LDAP_VALIDATION, ERR_ADMIN_CONFIG_NOTIFICATION_TARGETS_FAILED,
    ERR_ADMIN_CONFIG_NO_QUORUM, ERR_ADMIN_CONFIG_TOO_LARGE, ERR_ADMIN_GROUP_DISABLED,
    ERR_ADMIN_GROUP_NOT_EMPTY, ERR_ADMIN_INVALID_ACCESS_KEY, ERR_ADMIN_INVALID_ARGUMENT,
    ERR_ADMIN_INVALID_SECRET_KEY, ERR_ADMIN_NO_ACCESS_KEY, ERR_ADMIN_NO_SECRET_KEY,
    ERR_ADMIN_NO_SUCH_CONFIG_TARGET, ERR_ADMIN_NO_SUCH_GROUP, ERR_ADMIN_NO_SUCH_JOB,
    ERR_ADMIN_NO_SUCH_POLICY, ERR_ADMIN_NO_SUCH_USER, ERR_ADMIN_NO_SUCH_USER_LDAP_WARN,
    ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED, ERR_ADMIN_PROFILER_NOT_ENABLED,
    ERR_BUCKET_METADATA_NOT_INITIALIZED, ERR_IAM_NOT_INITIALIZED,
    ERR_INVALID_LIFECYCLE_QUERY_PARAMETER, ERR_INVALID_OBJECT_NAME,
    ERR_INVALID_OBJECT_NAME_PREFIX_SLASH, ERR_INVALID_RESOURCE_NAME, ERR_MALFORMED_JSON,
    ERR_MULTIPART_LISTING_IDENTITY, ERR_MULTIPART_LISTING_LEGACY, ERR_OBJECT_EXISTS_AS_DIRECTORY,
    ERR_REQUEST_BODY_PARSE, ERR_SERVER_NOT_INITIALIZED, ERR_SLOW_DOWN, MAX_E_CONFIG_JSON_SIZE,
    http_status,
};

pub(super) fn insert_from_request_body_parse(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_REQUEST_BODY_PARSE, APIError {
        code: error_code("RequestBodyParse"),
        description: "The request body failed to parse.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_EXISTS_AS_DIRECTORY, APIError {
        code: error_code("ObjectExistsAsDirectory"),
        description: "Object name already exists as a directory.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_OBJECT_NAME, APIError {
        code: error_code("InvalidObjectName"),
        description: "Object name contains unsupported characters.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_OBJECT_NAME_PREFIX_SLASH, APIError {
        code: error_code("InvalidObjectName"),
        description: "Object name contains a leading slash.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_RESOURCE_NAME, APIError {
        code: error_code("InvalidResourceName"),
        description: "Resource name contains bad components such as \"..\" or \".\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SERVER_NOT_INITIALIZED, APIError {
        code: error_code("ServerNotInitialized"),
        description: "Server not initialized yet, please try again.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_IAM_NOT_INITIALIZED, APIError {
        code: error_code("IAMNotInitialized"),
        description: "IAM sub-system not initialized yet, please try again.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_MULTIPART_LISTING_LEGACY, APIError {
        code: "MultipartListingNotReady".to_string(),
        description: "Legacy multipart uploads prevent a complete listing. Upgrade all writers, drain old uploads and run the multipart preflight check.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_MULTIPART_LISTING_IDENTITY, APIError {
        code: "MultipartListingMetadataInvalid".to_string(),
        description: "Multipart upload metadata is inconsistent. Run the multipart preflight check to locate the affected storage set.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SLOW_DOWN, APIError {
        code: "SlowDown".to_string(),
        description: "Please reduce your request rate".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_METADATA_NOT_INITIALIZED, APIError {
        code: error_code("BucketMetadataNotInitialized"),
        description: "Bucket metadata not initialized yet, please try again.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_JSON, APIError {
        code: error_code("MalformedJSON"),
        description: "The JSON you provided was not well-formed or did not validate against our published format.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_LIFECYCLE_QUERY_PARAMETER, APIError {
        code: error_code("InvalidLifecycleParameter"),
        description: "The boolean value provided for withUpdatedAt query parameter was invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_USER, APIError {
        code: error_code("AdminNoSuchUser"),
        description: "The specified user does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_USER_LDAP_WARN, APIError {
        code: error_code("AdminNoSuchUser"),
        description: "The specified user does not exist. If you meant a user in LDAP, use the LDAP user calls of the admin API".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_GROUP, APIError {
        code: error_code("AdminNoSuchGroup"),
        description: "The specified group does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_JOB, APIError {
        code: error_code("AdminNoSuchJob"),
        description: "The specified job does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_GROUP_NOT_EMPTY, APIError {
        code: error_code("AdminGroupNotEmpty"),
        description: "The specified group is not empty - cannot remove it.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_GROUP_DISABLED, APIError {
        code: error_code("AdminGroupDisabled"),
        description: "The specified group is disabled.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_POLICY, APIError {
        code: error_code("AdminNoSuchPolicy"),
        description: "The canned policy does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED, APIError {
        code: error_code("AdminPolicyChangeAlreadyApplied"),
        description: "The specified policy change is already in effect.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    errors.insert(ERR_ADMIN_INVALID_ARGUMENT, APIError {
        code: error_code("AdminInvalidArgument"),
        description: "Invalid arguments specified.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_ACCESS_KEY, APIError {
        code: error_code("AdminInvalidAccessKey"),
        description: "The access key is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_SECRET_KEY, APIError {
        code: error_code("AdminInvalidSecretKey"),
        description: "The secret key is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_ACCESS_KEY, APIError {
        code: error_code("AdminNoAccessKey"),
        description: "No access key was provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SECRET_KEY, APIError {
        code: error_code("AdminNoSecretKey"),
        description: "No secret key was provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_NO_QUORUM, APIError {
        code: error_code("AdminConfigNoQuorum"),
        description: "Configuration update failed because server quorum was not met".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_TOO_LARGE, APIError {
        code: error_code("AdminConfigTooLarge"),
        description: format!("Configuration data provided exceeds the allowed maximum of {} bytes", MAX_E_CONFIG_JSON_SIZE),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_CONFIG_TARGET, APIError {
        code: error_code("AdminNoSuchConfigTarget"),
        description: "No such named configuration target exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_BAD_JSON, APIError {
        code: error_code("AdminConfigBadJSON"),
        description: "JSON configuration provided is of incorrect format".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_ENV_OVERRIDDEN, APIError {
        code: error_code("AdminConfigEnvOverridden"),
        description: "Unable to update config via Admin API due to environment variable override".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_DUPLICATE_KEYS, APIError {
        code: error_code("AdminConfigDuplicateKeys"),
        description: "JSON configuration provided has objects with duplicate keys".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_INVALID_IDP_TYPE, APIError {
        code: error_code("AdminConfigInvalidIDPType"),
        description: format!("Invalid IDP configuration type - must be one of {}", &*s3lite_admin_types::VALID_IDP_CONFIG_TYPES),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME, APIError {
        code: error_code("AdminConfigLDAPNonDefaultConfigName"),
        description: "Only a single LDAP configuration is supported - config name must be empty or `_`".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_LDAP_VALIDATION, APIError {
        code: error_code("AdminConfigLDAPValidation"),
        description: "LDAP Configuration validation failed".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS, APIError {
        code: error_code("AdminConfigIDPCfgNameAlreadyExists"),
        description: "An IDP configuration with the given name already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST, APIError {
        code: error_code("AdminConfigIDPCfgNameDoesNotExist"),
        description: "No such IDP configuration exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_NOTIFICATION_TARGETS_FAILED, APIError {
        code: error_code("AdminNotificationTargetsTestFailed"),
        description: "Configuration update failed due an unsuccessful attempt to connect to one or more notification servers".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_PROFILER_NOT_ENABLED, APIError {
        code: error_code("AdminProfilerNotEnabled"),
        description: "Unable to perform the requested operation because profiling is not enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_BUCKET_QUOTA_EXCEEDED, APIError {
        code: error_code("AdminBucketQuotaExceeded"),
        description: "Bucket quota exceeded".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
