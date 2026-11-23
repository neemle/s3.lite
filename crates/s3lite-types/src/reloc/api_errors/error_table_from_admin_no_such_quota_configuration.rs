use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION,
    ERR_ADMIN_REBALANCE_ALREADY_STARTED, ERR_ADMIN_REBALANCE_NOT_STARTED, ERR_BACKEND_DOWN, ERR_BUSY,
    ERR_CLIENT_DISCONNECTED, ERR_EMPTY_REQUEST_BODY, ERR_EXPRESSION_TOO_LONG,
    ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_INVALID_CLIENT_TOKEN, ERR_HEAL_MISSING_BUCKET,
    ERR_HEAL_NOT_IMPLEMENTED, ERR_HEAL_NO_SUCH_PROCESS, ERR_HEAL_OVERLAPPING_PATHS,
    ERR_ILLEGAL_SQL_FUNCTION_ARGUMENT, ERR_INCORRECT_CONTINUATION_TOKEN, ERR_INSECURE_CLIENT_REQUEST,
    ERR_INVALID_COMPRESSION_FORMAT, ERR_INVALID_DATA_SOURCE, ERR_INVALID_EXPRESSION_TYPE,
    ERR_INVALID_KEY_PATH, ERR_INVALID_REQUEST, ERR_MAXIMUM_EXPIRES, ERR_OBJECT_TAMPERED,
    ERR_REQUEST_TIMEDOUT, ERR_SITE_REPLICATION_BACKEND_ISSUE,
    ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR, ERR_SITE_REPLICATION_BUCKET_META_ERROR,
    ERR_SITE_REPLICATION_CONFIG_MISSING, ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH,
    ERR_SITE_REPLICATION_IAM_ERROR, ERR_SITE_REPLICATION_INVALID_REQUEST,
    ERR_SITE_REPLICATION_PEER_RESP, ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR, ERR_TOO_MANY_REQUESTS,
    ERR_UNAUTHORIZED_ACCESS, ERR_UNSUPPORTED_FUNCTION, ERR_UNSUPPORTED_HOST_HEADER,
    ERR_UNSUPPORTED_METADATA, TamperError, http_status,
};

pub(super) fn insert_from_admin_no_such_quota_configuration(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION, APIError {
        code: "XMinioAdminNoSuchQuotaConfiguration".to_string(),
        description: "The quota configuration does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_INSECURE_CLIENT_REQUEST, APIError {
        code: "XMinioInsecureClientRequest".to_string(),
        description: "Cannot respond to plain-text request from TLS-encrypted server".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REQUEST_TIMEDOUT, APIError {
        code: "RequestTimeout".to_string(),
        description: "A timeout occurred while trying to lock a resource, please reduce your request rate".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_CLIENT_DISCONNECTED, APIError {
        code: "ClientDisconnected".to_string(),
        description: "Client disconnected before response was ready".to_string(),
        http_status_code: 499, // No official code, use nginx value.
        ..Default::default()
    });
    errors.insert(ERR_TOO_MANY_REQUESTS, APIError {
        code: "TooManyRequests".to_string(),
        description: "Please reduce your request rate".to_string(),
        http_status_code: http_status(StatusCode::TOO_MANY_REQUESTS),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_METADATA, APIError {
        code: "InvalidArgument".to_string(),
        description: "Your metadata headers are not supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_HOST_HEADER, APIError {
        code: "InvalidArgument".to_string(),
        description: "Your Host header is malformed.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    // The stored object cannot be served: a server-side data condition, not a
    // successful partial read. Upstream maps it to http.StatusPartialContent
    // (since ca6b4773e, 2017), which lets SDKs accept the XML error document
    // as object content; s3.lite deliberately diverges and returns 500.
    errors.insert(ERR_OBJECT_TAMPERED, APIError {
        code: "XMinioObjectTampered".to_string(),
        description: TamperError::ObjectTampered.to_string(),
        http_status_code: http_status(StatusCode::INTERNAL_SERVER_ERROR),
        ..Default::default()
    });

    errors.insert(ERR_SITE_REPLICATION_INVALID_REQUEST, APIError {
        code: "XMinioSiteReplicationInvalidRequest".to_string(),
        description: "Invalid site-replication request".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_PEER_RESP, APIError {
        code: "XMinioSiteReplicationPeerResp".to_string(),
        description: "Error received when contacting a peer site".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_BACKEND_ISSUE, APIError {
        code: "XMinioSiteReplicationBackendIssue".to_string(),
        description: "Error when requesting object layer backend".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR, APIError {
        code: "XMinioSiteReplicationServiceAccountError".to_string(),
        description: "Site replication related service account error".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR, APIError {
        code: "XMinioSiteReplicationBucketConfigError".to_string(),
        description: "Error while configuring replication on a bucket".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_BUCKET_META_ERROR, APIError {
        code: "XMinioSiteReplicationBucketMetaError".to_string(),
        description: "Error while replicating bucket metadata".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_IAM_ERROR, APIError {
        code: "XMinioSiteReplicationIAMError".to_string(),
        description: "Error while replicating an IAM item".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_CONFIG_MISSING, APIError {
        code: "XMinioSiteReplicationConfigMissingError".to_string(),
        description: "Site not found in site replication configuration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH, APIError {
        code: "XMinioSiteReplicationIAMConfigMismatch".to_string(),
        description: "IAM configuration mismatch between sites".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_REBALANCE_ALREADY_STARTED, APIError {
        code: "XMinioAdminRebalanceAlreadyStarted".to_string(),
        description: "Pool rebalance is already started".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_REBALANCE_NOT_STARTED, APIError {
        code: "XMinioAdminRebalanceNotStarted".to_string(),
        description: "Pool rebalance is not started".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_MAXIMUM_EXPIRES, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "X-Amz-Expires must be less than a week (in seconds); that is, the given X-Amz-Expires must be less than 604800 seconds".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    // Generic Invalid-Request error. Should be used for response errors only for unlikely
    // corner case errors for which introducing new APIErrorCode is not worth it. LogIf()
    // should be used to log the error at the source of the error for debugging purposes.
    errors.insert(ERR_INVALID_REQUEST, APIError {
        code: "InvalidRequest".to_string(),
        description: "Invalid Request".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_NOT_IMPLEMENTED, APIError {
        code: "XMinioHealNotImplemented".to_string(),
        description: "This server does not implement heal functionality.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_NO_SUCH_PROCESS, APIError {
        code: "XMinioHealNoSuchProcess".to_string(),
        description: "No such heal process is running on the server".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_INVALID_CLIENT_TOKEN, APIError {
        code: "XMinioHealInvalidClientToken".to_string(),
        description: "Client token mismatch".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_MISSING_BUCKET, APIError {
        code: "XMinioHealMissingBucket".to_string(),
        description: "A heal start request with a non-empty object-prefix parameter requires a bucket to be specified.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_ALREADY_RUNNING, APIError {
        code: "XMinioHealAlreadyRunning".to_string(),
        description: "".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_HEAL_OVERLAPPING_PATHS, APIError {
        code: "XMinioHealOverlappingPaths".to_string(),
        description: "".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BACKEND_DOWN, APIError {
        code: "XMinioBackendDown".to_string(),
        description: "Remote backend is unreachable".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INCORRECT_CONTINUATION_TOKEN, APIError {
        code: "InvalidArgument".to_string(),
        description: "The continuation token provided is incorrect".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    // S3 Select API Errors
    errors.insert(ERR_EMPTY_REQUEST_BODY, APIError {
        code: "EmptyRequestBody".to_string(),
        description: "Request body cannot be empty.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_FUNCTION, APIError {
        code: "UnsupportedFunction".to_string(),
        description: "Encountered an unsupported SQL function.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DATA_SOURCE, APIError {
        code: "InvalidDataSource".to_string(),
        description: "Invalid data source type. Only CSV and JSON are supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_EXPRESSION_TYPE, APIError {
        code: "InvalidExpressionType".to_string(),
        description: "The ExpressionType is invalid. Only SQL expressions are supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUSY, APIError {
        code: "ServerBusy".to_string(),
        description: "The service is unavailable. Please retry.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_UNAUTHORIZED_ACCESS, APIError {
        code: "UnauthorizedAccess".to_string(),
        description: "You are not authorized to perform this operation".to_string(),
        http_status_code: http_status(StatusCode::UNAUTHORIZED),
        ..Default::default()
    });
    errors.insert(ERR_EXPRESSION_TOO_LONG, APIError {
        code: "ExpressionTooLong".to_string(),
        description: "The SQL expression is too long: The maximum byte-length for the SQL expression is 256 KB.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ILLEGAL_SQL_FUNCTION_ARGUMENT, APIError {
        code: "IllegalSqlFunctionArgument".to_string(),
        description: "Illegal argument was used in the SQL function.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_KEY_PATH, APIError {
        code: "InvalidKeyPath".to_string(),
        description: "Key path in the SQL expression is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COMPRESSION_FORMAT, APIError {
        code: "InvalidCompressionFormat".to_string(),
        description: "The file is not in a supported compression format. Only GZIP is supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
