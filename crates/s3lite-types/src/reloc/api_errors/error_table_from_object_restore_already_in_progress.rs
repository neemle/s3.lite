use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ADMIN_NO_SUCH_ACCESS_KEY, ERR_ARN_NOTIFICATION,
    ERR_CONTENT_CHECKSUM_MISMATCH, ERR_CONTENT_SHA256_MISMATCH, ERR_EVENT_NOTIFICATION,
    ERR_FILTER_NAME_INVALID, ERR_FILTER_NAME_PREFIX, ERR_FILTER_NAME_SUFFIX, ERR_FILTER_VALUE_INVALID,
    ERR_INCOMPATIBLE_ENCRYPTION_METHOD, ERR_INSECURE_SSE_CUSTOMER_REQUEST,
    ERR_INVALID_COPY_PART_RANGE, ERR_INVALID_COPY_PART_RANGE_SOURCE, ERR_INVALID_ENCRYPTION_KEY_ID,
    ERR_INVALID_ENCRYPTION_METHOD, ERR_INVALID_ENCRYPTION_PARAMETERS,
    ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC, ERR_INVALID_SSE_CUSTOMER_ALGORITHM,
    ERR_INVALID_SSE_CUSTOMER_KEY, ERR_INVALID_SSE_CUSTOMER_PARAMETERS, ERR_INVALID_TAG_DIRECTIVE,
    ERR_INVALID_TOKEN, ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED, ERR_KMS_KEY_NOT_FOUND_EXCEPTION,
    ERR_KMS_NOT_CONFIGURED, ERR_METADATA_TOO_LARGE, ERR_MISSING_SSE_CUSTOMER_KEY,
    ERR_MISSING_SSE_CUSTOMER_KEY_MD5, ERR_NO_ACCESS_KEY, ERR_NO_TOKEN_REVOKE_TYPE,
    ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS, ERR_OVERLAPPING_CONFIGS,
    ERR_OVERLAPPING_FILTER_NOTIFICATION, ERR_REGION_NOTIFICATION, ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH,
    ERR_SSE_ENCRYPTED_OBJECT, ERR_SSE_MULTIPART_ENCRYPTED, ERR_STORAGE_FULL,
    ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR, ERR_UNSUPPORTED_NOTIFICATION, http_status,
};

pub(super) fn insert_from_object_restore_already_in_progress(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS, APIError {
        code: "RestoreAlreadyInProgress".to_string(),
        description: "Object restore is already in progress".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR, APIError {
        code: "TransitionStorageClassNotFoundError".to_string(),
        description: "The transition storage class was not found".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });

    // Bucket notification related errors.
    errors.insert(ERR_EVENT_NOTIFICATION, APIError {
        code: "InvalidArgument".to_string(),
        description: "A specified event is not supported for notifications.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ARN_NOTIFICATION, APIError {
        code: "InvalidArgument".to_string(),
        description: "A specified destination ARN does not exist or is not well-formed. Verify the destination ARN.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REGION_NOTIFICATION, APIError {
        code: "InvalidArgument".to_string(),
        description: "A specified destination is in a different region than the bucket. You must use a destination that resides in the same region as the bucket.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OVERLAPPING_FILTER_NOTIFICATION, APIError {
        code: "InvalidArgument".to_string(),
        description: "An object key name filtering rule defined with overlapping prefixes, overlapping suffixes, or overlapping combinations of prefixes and suffixes for the same event types.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_FILTER_NAME_INVALID, APIError {
        code: "InvalidArgument".to_string(),
        description: "filter rule name must be either prefix or suffix".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_FILTER_NAME_PREFIX, APIError {
        code: "InvalidArgument".to_string(),
        description: "Cannot specify more than one prefix rule in a filter.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_FILTER_NAME_SUFFIX, APIError {
        code: "InvalidArgument".to_string(),
        description: "Cannot specify more than one suffix rule in a filter.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_FILTER_VALUE_INVALID, APIError {
        code: "InvalidArgument".to_string(),
        description: "Size of filter rule value cannot exceed 1024 bytes in UTF-8 representation".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OVERLAPPING_CONFIGS, APIError {
        code: "InvalidArgument".to_string(),
        description: "Configurations overlap. Configurations on the same bucket cannot share a common event type.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_NOTIFICATION, APIError {
        code: "UnsupportedNotification".to_string(),
        description: "s3.lite does not support Topic or Cloud Function based notifications.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COPY_PART_RANGE, APIError {
        code: "InvalidArgument".to_string(),
        description: "The x-amz-copy-source-range value must be of the form bytes=first-last where first and last are the zero-based offsets of the first and last bytes to copy".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COPY_PART_RANGE_SOURCE, APIError {
        code: "InvalidArgument".to_string(),
        description: "Range specified is not valid for source object".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_METADATA_TOO_LARGE, APIError {
        code: "MetadataTooLarge".to_string(),
        description: "Your metadata headers exceed the maximum allowed metadata size.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TAG_DIRECTIVE, APIError {
        code: "InvalidArgument".to_string(),
        description: "Unknown tag directive.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ENCRYPTION_METHOD, APIError {
        code: "InvalidArgument".to_string(),
        description: "Server Side Encryption with AWS KMS managed key requires HTTP header x-amz-server-side-encryption : aws:kms".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INCOMPATIBLE_ENCRYPTION_METHOD, APIError {
        code: "InvalidArgument".to_string(),
        description: "Server Side Encryption with Customer provided key is incompatible with the encryption method specified".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ENCRYPTION_KEY_ID, APIError {
        code: "InvalidRequest".to_string(),
        description: "The specified KMS KeyID contains unsupported characters".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INSECURE_SSE_CUSTOMER_REQUEST, APIError {
        code: "InvalidRequest".to_string(),
        description: "Requests specifying Server Side Encryption with Customer provided keys must be made over a secure connection.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SSE_MULTIPART_ENCRYPTED, APIError {
        code: "InvalidRequest".to_string(),
        description: "The multipart upload initiate requested encryption. Subsequent part requests must include the appropriate encryption parameters.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SSE_ENCRYPTED_OBJECT, APIError {
        code: "InvalidRequest".to_string(),
        description: "The object was stored using a form of Server Side Encryption. The correct parameters must be provided to retrieve the object.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ENCRYPTION_PARAMETERS, APIError {
        code: "InvalidRequest".to_string(),
        description: "The encryption parameters are not applicable to this object.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC, APIError {
        code: "InvalidRequest".to_string(),
        description: "SSE-C encryption parameters are not supported on replicated bucket.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_SSE_CUSTOMER_ALGORITHM, APIError {
        code: "InvalidArgument".to_string(),
        description: "Requests specifying Server Side Encryption with Customer provided keys must provide a valid encryption algorithm.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_SSE_CUSTOMER_KEY, APIError {
        code: "InvalidArgument".to_string(),
        description: "The secret key was invalid for the specified algorithm.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_SSE_CUSTOMER_KEY, APIError {
        code: "InvalidArgument".to_string(),
        description: "Requests specifying Server Side Encryption with Customer provided keys must provide an appropriate secret key.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_SSE_CUSTOMER_KEY_MD5, APIError {
        code: "InvalidArgument".to_string(),
        description: "Requests specifying Server Side Encryption with Customer provided keys must provide the client calculated MD5 of the secret key.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH, APIError {
        code: "InvalidArgument".to_string(),
        description: "The calculated MD5 hash of the key did not match the hash that was provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_SSE_CUSTOMER_PARAMETERS, APIError {
        code: "InvalidArgument".to_string(),
        description: "The provided encryption parameters did not match the ones used originally.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_KMS_NOT_CONFIGURED, APIError {
        code: "NotImplemented".to_string(),
        description: "Server side encryption specified but KMS is not configured".to_string(),
        http_status_code: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    errors.insert(ERR_KMS_KEY_NOT_FOUND_EXCEPTION, APIError {
        code: "KMS.NotFoundException".to_string(),
        description: "Invalid keyId".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED, APIError {
        code: "KMS.DefaultKeyAlreadyConfiguredException".to_string(),
        description: "A default encryption already exists and cannot be changed on KMS".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_NO_ACCESS_KEY, APIError {
        code: "AccessDenied".to_string(),
        description: "No AWSAccessKey was presented".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TOKEN, APIError {
        code: "InvalidTokenId".to_string(),
        description: "The security token included in the request is invalid".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_NO_TOKEN_REVOKE_TYPE, APIError {
        code: "InvalidArgument".to_string(),
        description: "No token revoke type specified and one could not be inferred from the request".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_ACCESS_KEY, APIError {
        code: error_code("AdminNoSuchAccessKey"),
        description: "The specified access key does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });

    // S3 extensions.
    errors.insert(ERR_CONTENT_SHA256_MISMATCH, APIError {
        code: "XAmzContentSHA256Mismatch".to_string(),
        description: "The provided 'x-amz-content-sha256' header does not match what was computed.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_CONTENT_CHECKSUM_MISMATCH, APIError {
        code: "XAmzContentChecksumMismatch".to_string(),
        description: "The provided 'x-amz-checksum' header does not match what was computed.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    // s3.lite extensions.
    errors.insert(ERR_STORAGE_FULL, APIError {
        code: error_code("StorageFull"),
        description: "Storage backend has reached its minimum free drive threshold. Please delete a few objects to proceed.".to_string(),
        http_status_code: http_status(StatusCode::INSUFFICIENT_STORAGE),
        ..Default::default()
    });
}
