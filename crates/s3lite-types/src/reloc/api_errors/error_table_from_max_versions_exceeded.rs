use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_BAD_REQUEST, ERR_BUCKET_ALREADY_OWNED_BY_YOU,
    ERR_BUCKET_REMOTE_ALREADY_EXISTS, ERR_BUCKET_REMOTE_ARN_INVALID,
    ERR_BUCKET_REMOTE_ARN_TYPE_INVALID, ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE,
    ERR_BUCKET_REMOTE_LABEL_IN_USE, ERR_BUCKET_REMOTE_REMOVE_DISALLOWED, ERR_BUCKET_TAGGING_NOT_FOUND,
    ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, ERR_INVALID_DURATION, ERR_INVALID_PREFIX_MARKER,
    ERR_INVALID_QUERY_PARAMS, ERR_INVALID_RETENTION_DATE, ERR_KEY_TOO_LONG_ERROR,
    ERR_MAX_VERSIONS_EXCEEDED, ERR_NO_SUCH_CORS_CONFIGURATION, ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION,
    ERR_NO_SUCH_WEBSITE_CONFIGURATION, ERR_OBJECT_LOCKED, ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED,
    ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND, ERR_OBJECT_LOCK_INVALID_HEADERS,
    ERR_PAST_OBJECT_LOCK_RETAIN_DATE, ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR,
    ERR_REMOTE_TARGET_DENY_ADD_ERROR, ERR_REMOTE_TARGET_NOT_FOUND_ERROR,
    ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR,
    ERR_REPLICATION_BUCKET_NEEDS_VERSIONING_ERROR, ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR,
    ERR_REPLICATION_DENY_EDIT_ERROR, ERR_REPLICATION_DESTINATION_MISSING_LOCK,
    ERR_REPLICATION_NEEDS_VERSIONING_ERROR, ERR_REPLICATION_NO_EXISTING_OBJECTS,
    ERR_REPLICATION_PERMISSION_CHECK_ERROR, ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
    ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR, ERR_REPLICATION_VALIDATION_ERROR,
    ERR_UNKNOWN_WORM_MODE_DIRECTIVE, ERR_UNSIGNED_HEADERS, http_status,
};

pub(super) fn insert_from_max_versions_exceeded(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_MAX_VERSIONS_EXCEEDED, APIError {
        code: "MaxVersionsExceeded".to_string(),
        description: "You've exceeded the limit on the number of versions you can create on this object".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_PREFIX_MARKER, APIError {
        code: "InvalidPrefixMarker".to_string(),
        description: "Invalid marker prefix combination".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BAD_REQUEST, APIError {
        code: "BadRequest".to_string(),
        description: "400 BadRequest".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_KEY_TOO_LONG_ERROR, APIError {
        code: "KeyTooLongError".to_string(),
        description: "Your key is too long".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSIGNED_HEADERS, APIError {
        code: "AccessDenied".to_string(),
        description: "There were headers present in the request which were not signed".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_QUERY_PARAMS, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "Query-string authentication version 4 requires the X-Amz-Algorithm, X-Amz-Credential, X-Amz-Signature, X-Amz-Date, X-Amz-SignedHeaders, and X-Amz-Expires parameters.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_ALREADY_OWNED_BY_YOU, APIError {
        code: "BucketAlreadyOwnedByYou".to_string(),
        description: "Your previous request to create the named bucket succeeded and you already own it.".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DURATION, APIError {
        code: "InvalidDuration".to_string(),
        description: "Duration provided in the request is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, APIError {
        code: "InvalidRequest".to_string(),
        description: "Bucket is missing ObjectLockConfiguration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_TAGGING_NOT_FOUND, APIError {
        code: "NoSuchTagSet".to_string(),
        description: "The TagSet does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND, APIError {
        code: "ObjectLockConfigurationNotFoundError".to_string(),
        description: "Object Lock configuration does not exist for this bucket".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED, APIError {
        code: "InvalidBucketState".to_string(),
        description: "Object Lock configuration cannot be enabled on existing buckets".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_CORS_CONFIGURATION, APIError {
        code: "NoSuchCORSConfiguration".to_string(),
        description: "The CORS configuration does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_WEBSITE_CONFIGURATION, APIError {
        code: "NoSuchWebsiteConfiguration".to_string(),
        description: "The specified bucket does not have a website configuration".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, APIError {
        code: "ReplicationConfigurationNotFoundError".to_string(),
        description: "The replication configuration was not found".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR, APIError {
        code: "RemoteDestinationNotFoundError".to_string(),
        description: "The remote destination bucket does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_DESTINATION_MISSING_LOCK, APIError {
        code: "ReplicationDestinationMissingLockError".to_string(),
        description: "The replication destination bucket does not have object locking enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REMOTE_TARGET_NOT_FOUND_ERROR, APIError {
        code: error_code("AdminRemoteTargetNotFoundError"),
        description: "The remote target does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_REMOTE_CONNECTION_ERROR, APIError {
        code: error_code("AdminReplicationRemoteConnectionError"),
        description: "Remote service connection error".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR, APIError {
        code: error_code("AdminReplicationBandwidthLimitError"),
        description: "Bandwidth limit for remote target must be at least 100MBps".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_NO_EXISTING_OBJECTS, APIError {
        code: error_code("ReplicationNoExistingObjects"),
        description: "No matching ExistingObjects rule enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REMOTE_TARGET_DENY_ADD_ERROR, APIError {
        code: error_code("AdminRemoteTargetDenyAdd"),
        description: "Cannot add remote target endpoint since this server is in a cluster replication setup".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_DENY_EDIT_ERROR, APIError {
        code: error_code("ReplicationDenyEdit"),
        description: "Cannot alter local replication config since this server is in a cluster replication setup".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE, APIError {
        code: error_code("AdminRemoteIdenticalToSource"),
        description: "The remote target cannot be identical to source".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ALREADY_EXISTS, APIError {
        code: error_code("AdminBucketRemoteAlreadyExists"),
        description: "The remote target already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_LABEL_IN_USE, APIError {
        code: error_code("AdminBucketRemoteLabelInUse"),
        description: "The remote target with this label already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_REMOVE_DISALLOWED, APIError {
        code: error_code("AdminRemoteRemoveDisallowed"),
        description: "This ARN is in use by an existing configuration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ARN_TYPE_INVALID, APIError {
        code: error_code("AdminRemoteARNTypeInvalid"),
        description: "The bucket remote ARN type is not valid".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ARN_INVALID, APIError {
        code: error_code("AdminRemoteArnInvalid"),
        description: "The bucket remote ARN does not have correct format".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, APIError {
        code: "RemoteTargetNotVersionedError".to_string(),
        description: "The remote target does not have versioning enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR, APIError {
        code: "ReplicationSourceNotVersionedError".to_string(),
        description: "The replication source does not have versioning enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_NEEDS_VERSIONING_ERROR, APIError {
        code: "InvalidRequest".to_string(),
        description: "Versioning must be 'Enabled' on the bucket to apply a replication configuration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_BUCKET_NEEDS_VERSIONING_ERROR, APIError {
        code: "InvalidRequest".to_string(),
        description: "Versioning must be 'Enabled' on the bucket to add a replication target".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_VALIDATION_ERROR, APIError {
        code: "InvalidRequest".to_string(),
        description: "Replication validation failed on target".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_PERMISSION_CHECK_ERROR, APIError {
        code: "ReplicationPermissionCheck".to_string(),
        description: format!("{} cannot be specified in request. Request cannot be completed", s3lite_http::internal::http::SRV_SOURCE_REPLICATION_CHECK.get()),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION, APIError {
        code: "NoSuchObjectLockConfiguration".to_string(),
        description: "The specified object does not have a ObjectLock configuration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_LOCKED, APIError {
        code: "InvalidRequest".to_string(),
        description: "Object is WORM protected and cannot be overwritten".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_RETENTION_DATE, APIError {
        code: "InvalidRequest".to_string(),
        description: "Date must be provided in ISO 8601 format".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PAST_OBJECT_LOCK_RETAIN_DATE, APIError {
        code: "InvalidRequest".to_string(),
        description: "the retain until date must be in the future".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNKNOWN_WORM_MODE_DIRECTIVE, APIError {
        code: "InvalidRequest".to_string(),
        description: "unknown wormMode directive".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_LOCK_INVALID_HEADERS, APIError {
        code: "InvalidRequest".to_string(),
        description: "x-amz-object-lock-retain-until-date and x-amz-object-lock-mode must both be supplied".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
