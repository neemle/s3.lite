use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ACCESS_DENIED, ERR_ACCESS_KEY_DISABLED, ERR_ADMIN_OPEN_ID_NOT_ENABLED,
    ERR_BAD_DIGEST, ERR_ENTITY_TOO_LARGE, ERR_ENTITY_TOO_SMALL, ERR_EXCESS_DATA, ERR_INCOMPLETE_BODY,
    ERR_INTERNAL_ERROR, ERR_INVALID_ACCESS_KEY_ID, ERR_INVALID_ARGUMENT, ERR_INVALID_BUCKET_NAME,
    ERR_INVALID_COPY_DEST, ERR_INVALID_COPY_SOURCE, ERR_INVALID_DIGEST, ERR_INVALID_ENCODING_METHOD,
    ERR_INVALID_LIFECYCLE_WITH_OBJECT_LOCK, ERR_INVALID_MAX_KEYS, ERR_INVALID_MAX_PARTS,
    ERR_INVALID_MAX_UPLOADS, ERR_INVALID_METADATA_DIRECTIVE, ERR_INVALID_PART_NUMBER,
    ERR_INVALID_PART_NUMBER_MARKER, ERR_INVALID_POLICY_DOCUMENT, ERR_INVALID_RANGE,
    ERR_INVALID_RANGE_PART_NUMBER, ERR_INVALID_REQUEST_BODY, ERR_INVALID_STORAGE_CLASS,
    ERR_MALFORMED_XML, ERR_MISSING_CONTENT_LENGTH, ERR_MISSING_CONTENT_MD5,
    ERR_MISSING_REQUEST_BODY_ERROR, ERR_MISSING_SECURITY_HEADER, ERR_NO_SUCH_BUCKET,
    ERR_NO_SUCH_BUCKET_LIFECYCLE, ERR_NO_SUCH_BUCKET_POLICY, ERR_NO_SUCH_BUCKET_SSE_CONFIG,
    ERR_NO_SUCH_KEY, ERR_NO_SUCH_LIFECYCLE_CONFIGURATION, ERR_POLICY_INVALID_NAME,
    ERR_POLICY_TOO_LARGE, http_status,
};

pub(super) fn insert_from_invalid_copy_dest(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_INVALID_COPY_DEST, APIError {
        code: "InvalidRequest".to_string(),
        description: "This copy request is illegal because it is trying to copy an object to itself without changing the object's metadata, storage class, website redirect location or encryption attributes.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COPY_SOURCE, APIError {
        code: "InvalidArgument".to_string(),
        description: "Copy Source must mention the source bucket and key: sourcebucket/sourcekey.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_METADATA_DIRECTIVE, APIError {
        code: "InvalidArgument".to_string(),
        description: "Unknown metadata directive.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_STORAGE_CLASS, APIError {
        code: "InvalidStorageClass".to_string(),
        description: "Invalid storage class.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_REQUEST_BODY, APIError {
        code: "InvalidArgument".to_string(),
        description: "Body shouldn't be set for this request.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_MAX_UPLOADS, APIError {
        code: "InvalidArgument".to_string(),
        description: "Argument max-uploads must be an integer between 0 and 2147483647".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_MAX_KEYS, APIError {
        code: "InvalidArgument".to_string(),
        description: "Argument maxKeys must be an integer between 0 and 2147483647".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ENCODING_METHOD, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid Encoding Method specified in Request".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_MAX_PARTS, APIError {
        code: "InvalidArgument".to_string(),
        description: "Part number must be an integer between 1 and 10000, inclusive".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_PART_NUMBER_MARKER, APIError {
        code: "InvalidArgument".to_string(),
        description: "Argument partNumberMarker must be an integer.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_PART_NUMBER, APIError {
        code: "InvalidPartNumber".to_string(),
        description: "The requested partnumber is not satisfiable".to_string(),
        http_status_code: http_status(StatusCode::RANGE_NOT_SATISFIABLE),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_POLICY_DOCUMENT, APIError {
        code: "InvalidPolicyDocument".to_string(),
        description: "The content of the form does not meet the conditions specified in the policy document.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ACCESS_DENIED, APIError {
        code: "AccessDenied".to_string(),
        description: "Access Denied.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_BAD_DIGEST, APIError {
        code: "BadDigest".to_string(),
        description: "The Content-MD5 you specified did not match what we received.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ENTITY_TOO_SMALL, APIError {
        code: "EntityTooSmall".to_string(),
        description: "Your proposed upload is smaller than the minimum allowed object size.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ENTITY_TOO_LARGE, APIError {
        code: "EntityTooLarge".to_string(),
        description: "Your proposed upload exceeds the maximum allowed object size.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EXCESS_DATA, APIError {
        code: "ExcessData".to_string(),
        description: "More data provided than indicated content length".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_INVALID_NAME, APIError {
        code: "PolicyInvalidName".to_string(),
        description: "Policy name may not contain comma".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_OPEN_ID_NOT_ENABLED, APIError {
        code: "OpenIDNotEnabled".to_string(),
        description: "No enabled OpenID Connect identity providers".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_TOO_LARGE, APIError {
        code: "PolicyTooLarge".to_string(),
        description: "Policy exceeds the maximum allowed document size.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INCOMPLETE_BODY, APIError {
        code: "IncompleteBody".to_string(),
        description: "You did not provide the number of bytes specified by the Content-Length HTTP header.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INTERNAL_ERROR, APIError {
        code: "InternalError".to_string(),
        description: "We encountered an internal error, please try again.".to_string(),
        http_status_code: http_status(StatusCode::INTERNAL_SERVER_ERROR),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ACCESS_KEY_ID, APIError {
        code: "InvalidAccessKeyId".to_string(),
        description: "The Access Key Id you provided does not exist in our records.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ACCESS_KEY_DISABLED, APIError {
        code: "InvalidAccessKeyId".to_string(),
        description: "Your account is disabled; please contact your administrator.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_ARGUMENT, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid argument".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_BUCKET_NAME, APIError {
        code: "InvalidBucketName".to_string(),
        description: "The specified bucket is not valid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DIGEST, APIError {
        code: "InvalidDigest".to_string(),
        description: "The Content-Md5 you specified is not valid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_RANGE, APIError {
        code: "InvalidRange".to_string(),
        description: "The requested range is not satisfiable".to_string(),
        http_status_code: http_status(StatusCode::RANGE_NOT_SATISFIABLE),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_RANGE_PART_NUMBER, APIError {
        code: "InvalidRequest".to_string(),
        description: "Cannot specify both Range header and partNumber query parameter".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_XML, APIError {
        code: "MalformedXML".to_string(),
        description: "The XML you provided was not well-formed or did not validate against our published schema.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_CONTENT_LENGTH, APIError {
        code: "MissingContentLength".to_string(),
        description: "You must provide the Content-Length HTTP header.".to_string(),
        http_status_code: http_status(StatusCode::LENGTH_REQUIRED),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_CONTENT_MD5, APIError {
        code: "MissingContentMD5".to_string(),
        description: "Missing or invalid required header for this request: Content-Md5 or Amz-Content-Checksum".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_SECURITY_HEADER, APIError {
        code: "MissingSecurityHeader".to_string(),
        description: "Your request was missing a required header".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_REQUEST_BODY_ERROR, APIError {
        code: "MissingRequestBodyError".to_string(),
        description: "Request body is empty.".to_string(),
        http_status_code: http_status(StatusCode::LENGTH_REQUIRED),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_BUCKET, APIError {
        code: "NoSuchBucket".to_string(),
        description: "The specified bucket does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_BUCKET_POLICY, APIError {
        code: "NoSuchBucketPolicy".to_string(),
        description: "The bucket policy does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_BUCKET_LIFECYCLE, APIError {
        code: "NoSuchBucketLifecycle".to_string(),
        description: "The bucket lifecycle configuration does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_LIFECYCLE_CONFIGURATION, APIError {
        code: "NoSuchLifecycleConfiguration".to_string(),
        description: "The lifecycle configuration does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_LIFECYCLE_WITH_OBJECT_LOCK, APIError {
        code: "InvalidLifecycleWithObjectLock".to_string(),
        description: "The lifecycle configuration containing MaxNoncurrentVersions is not supported with object locking".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_BUCKET_SSE_CONFIG, APIError {
        code: "ServerSideEncryptionConfigurationNotFoundError".to_string(),
        description: "The server side encryption configuration was not found".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_KEY, APIError {
        code: "NoSuchKey".to_string(),
        description: "The specified key does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
}
