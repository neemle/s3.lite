use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ALL_ACCESS_DISABLED, ERR_AUTHORIZATION_HEADER_MALFORMED,
    ERR_AUTH_HEADER_EMPTY, ERR_BUCKET_ALREADY_EXISTS, ERR_BUCKET_NOT_EMPTY, ERR_CRED_MALFORMED,
    ERR_EXPIRED_PRESIGN_REQUEST, ERR_INVALID_OBJECT_STATE, ERR_INVALID_PART, ERR_INVALID_PART_ORDER,
    ERR_INVALID_QUERY_SIGNATURE_ALGO, ERR_INVALID_REGION, ERR_INVALID_REQUEST_VERSION,
    ERR_INVALID_SERVICE_S3, ERR_INVALID_SERVICE_STS, ERR_INVALID_VERSION_ID,
    ERR_MALFORMED_CREDENTIAL_DATE, ERR_MALFORMED_DATE, ERR_MALFORMED_EXPIRES,
    ERR_MALFORMED_POST_REQUEST, ERR_MALFORMED_PRESIGNED_DATE, ERR_METHOD_NOT_ALLOWED,
    ERR_MISSING_CRED_TAG, ERR_MISSING_DATE_HEADER, ERR_MISSING_FIELDS, ERR_MISSING_PART,
    ERR_MISSING_SIGN_HEADERS_TAG, ERR_MISSING_SIGN_TAG, ERR_NEGATIVE_EXPIRES, ERR_NOT_IMPLEMENTED,
    ERR_NO_SUCH_UPLOAD, ERR_NO_SUCH_VERSION, ERR_POLICY_INVALID_VERSION, ERR_POST_FILE_REQUIRED,
    ERR_PRECONDITION_FAILED, ERR_REQUEST_NOT_READY_YET, ERR_REQUEST_TIME_TOO_SKEWED,
    ERR_SIGNATURE_DOES_NOT_MATCH, ERR_SIGNATURE_VERSION_NOT_SUPPORTED, ERR_SLOW_DOWN_READ,
    ERR_SLOW_DOWN_WRITE, http_status,
};

pub(super) fn insert_from_no_such_upload(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_NO_SUCH_UPLOAD, APIError {
        code: "NoSuchUpload".to_string(),
        description: "The specified multipart upload does not exist. The upload ID may be invalid, or the upload may have been aborted or completed.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_VERSION_ID, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid version id specified".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_NO_SUCH_VERSION, APIError {
        code: "NoSuchVersion".to_string(),
        description: "The specified version does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_NOT_IMPLEMENTED, APIError {
        code: "NotImplemented".to_string(),
        description: "A header you provided implies functionality that is not implemented".to_string(),
        http_status_code: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    errors.insert(ERR_PRECONDITION_FAILED, APIError {
        code: "PreconditionFailed".to_string(),
        description: "At least one of the pre-conditions you specified did not hold".to_string(),
        http_status_code: http_status(StatusCode::PRECONDITION_FAILED),
        ..Default::default()
    });
    errors.insert(ERR_REQUEST_TIME_TOO_SKEWED, APIError {
        code: "RequestTimeTooSkewed".to_string(),
        description: "The difference between the request time and the server's time is too large.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_SIGNATURE_DOES_NOT_MATCH, APIError {
        code: "SignatureDoesNotMatch".to_string(),
        description: "The request signature we calculated does not match the signature you provided. Check your key and signing method.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_METHOD_NOT_ALLOWED, APIError {
        code: "MethodNotAllowed".to_string(),
        description: "The specified method is not allowed against this resource.".to_string(),
        http_status_code: http_status(StatusCode::METHOD_NOT_ALLOWED),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_PART, APIError {
        code: "InvalidPart".to_string(),
        description: "One or more of the specified parts could not be found.  The part may not have been uploaded, or the specified entity tag may not match the part's entity tag.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_PART, APIError {
        code: "InvalidRequest".to_string(),
        description: "You must specify at least one part".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_PART_ORDER, APIError {
        code: "InvalidPartOrder".to_string(),
        description: "The list of parts was not in ascending order. The parts list must be specified in order by part number.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_OBJECT_STATE, APIError {
        code: "InvalidObjectState".to_string(),
        description: "The operation is not valid for the current state of the object.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_AUTHORIZATION_HEADER_MALFORMED, APIError {
        code: "AuthorizationHeaderMalformed".to_string(),
        description: "The authorization header is malformed; the region is wrong; expecting 'us-east-1'.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_POST_REQUEST, APIError {
        code: "MalformedPOSTRequest".to_string(),
        description: "The body of your POST request is not well-formed multipart/form-data.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_POST_FILE_REQUIRED, APIError {
        code: "InvalidArgument".to_string(),
        description: "POST requires exactly one file upload per request.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SIGNATURE_VERSION_NOT_SUPPORTED, APIError {
        code: "InvalidRequest".to_string(),
        description: "The authorization mechanism you have provided is not supported. Please use AWS4-HMAC-SHA256.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_NOT_EMPTY, APIError {
        code: "BucketNotEmpty".to_string(),
        description: "The bucket you tried to delete is not empty".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_ALREADY_EXISTS, APIError {
        code: "BucketAlreadyExists".to_string(),
        description: "The requested bucket name is not available. The bucket namespace is shared by all users of the system. Please select a different name and try again.".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_ALL_ACCESS_DISABLED, APIError {
        code: "AllAccessDisabled".to_string(),
        description: "All access to this resource has been disabled.".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_INVALID_VERSION, APIError {
        code: "MalformedPolicy".to_string(),
        description: "The policy must contain a valid version string".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_FIELDS, APIError {
        code: "MissingFields".to_string(),
        description: "Missing fields in request.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_CRED_TAG, APIError {
        code: "InvalidRequest".to_string(),
        description: "Missing Credential field for this request.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_CRED_MALFORMED, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "Error parsing the X-Amz-Credential parameter; the Credential is mal-formed; expecting \"<YOUR-AKID>/YYYYMMDD/REGION/SERVICE/aws4_request\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_DATE, APIError {
        code: "MalformedDate".to_string(),
        description: "Invalid date format header, expected to be in ISO8601, RFC1123 or RFC1123Z time format.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_PRESIGNED_DATE, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "X-Amz-Date must be in the ISO8601 Long Format \"yyyyMMdd'T'HHmmss'Z'\"".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_CREDENTIAL_DATE, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "Error parsing the X-Amz-Credential parameter; incorrect date format. This date in the credential must be in the format \"yyyyMMdd\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_REGION, APIError {
        code: "InvalidRegion".to_string(),
        description: "Region does not match.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_SERVICE_S3, APIError {
        code: "AuthorizationParametersError".to_string(),
        description: "Error parsing the Credential/X-Amz-Credential parameter; incorrect service. This endpoint belongs to \"s3\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_SERVICE_STS, APIError {
        code: "AuthorizationParametersError".to_string(),
        description: "Error parsing the Credential parameter; incorrect service. This endpoint belongs to \"sts\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_REQUEST_VERSION, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "Error parsing the X-Amz-Credential parameter; incorrect terminal. This endpoint uses \"aws4_request\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_SIGN_TAG, APIError {
        code: "AccessDenied".to_string(),
        description: "Signature header missing Signature field.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_SIGN_HEADERS_TAG, APIError {
        code: "InvalidArgument".to_string(),
        description: "Signature header missing SignedHeaders field.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_EXPIRES, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "X-Amz-Expires should be a number".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_NEGATIVE_EXPIRES, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "X-Amz-Expires must be non-negative".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_AUTH_HEADER_EMPTY, APIError {
        code: "InvalidArgument".to_string(),
        description: "Authorization header is invalid -- one and only one ' ' (space) required.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_DATE_HEADER, APIError {
        code: "AccessDenied".to_string(),
        description: "AWS authentication requires a valid Date or x-amz-date header".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_QUERY_SIGNATURE_ALGO, APIError {
        code: "AuthorizationQueryParametersError".to_string(),
        description: "X-Amz-Algorithm only supports \"AWS4-HMAC-SHA256\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EXPIRED_PRESIGN_REQUEST, APIError {
        code: "AccessDenied".to_string(),
        description: "Request has expired".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_REQUEST_NOT_READY_YET, APIError {
        code: "AccessDenied".to_string(),
        description: "Request is not valid yet".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_SLOW_DOWN_READ, APIError {
        code: "SlowDownRead".to_string(),
        description: "Resource requested is unreadable, please reduce your request rate".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_SLOW_DOWN_WRITE, APIError {
        code: "SlowDownWrite".to_string(),
        description: "Resource requested is unwritable, please reduce your request rate".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
}
