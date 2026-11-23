//! R8 (W3): the S3 API error vocabulary. `APIError`, `APIErrorResponse` (the XML error body), `APIErrorCode` with all
//! `ErrXxx` codes (the numbering is the Go iota order, pinned by the stringer table below) and the `errorCodes` table
//! (code -> `APIError`) were part of `cmd::api_errors` (Go `cmd/api-errors.go`); that stem re-exports this module.
//! `toAPIError` / `toAPIErrorCode` / `getAPIErrorResponse` map storage errors and read the site region, so they stay in
//! `cmd`; the region-dependent `ToAPIErr*` lookups stay there as an extension trait over the pure
//! [`errorCodeMap::ToAPIErrWithRegion`].
#![warn(unused_must_use)]
use crate::prelude::Error;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use http::StatusCode;
use s3lite_xmlio as xml;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// The numeric HTTP status of an API error.
pub const fn http_status(code: StatusCode) -> i32 {
    code.as_u16() as i32
}

// APIError structure
#[derive(Debug, Clone, Default, PartialEq)]
pub struct APIError {
    pub code: String,
    pub description: String,
    pub http_status_code: i32,
    pub object_size: String,
    pub range_requested: String,
}

// APIErrorResponse - error response format
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "Error")]
pub struct APIErrorResponse {
    #[serde(skip)]
    pub xml_name: xml::Name,
    #[serde(rename = "Code")]
    pub code: String,
    #[serde(rename = "Message")]
    pub message: String,
    #[serde(rename = "Key", skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(rename = "BucketName", skip_serializing_if = "String::is_empty")]
    pub bucket_name: String,
    #[serde(rename = "Resource")]
    pub resource: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "RequestId")]
    pub request_id: String,
    #[serde(rename = "HostId")]
    pub host_id: String,
    #[serde(rename = "ActualObjectSize", skip_serializing_if = "String::is_empty")]
    pub actual_object_size: String,
    #[serde(rename = "RangeRequested", skip_serializing_if = "String::is_empty")]
    pub range_requested: String,
}

// APIErrorCode type of error status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct APIErrorCode(pub i32);

//go:generate stringer -type=APIErrorCode -trimprefix=Err $GOFILE

// Error codes, non exhaustive list - http://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
// (iota numbering preserved from the Go const block)
pub const ERR_NONE: APIErrorCode = APIErrorCode(0);
pub const ERR_ACCESS_DENIED: APIErrorCode = APIErrorCode(1);
pub const ERR_BAD_DIGEST: APIErrorCode = APIErrorCode(2);
pub const ERR_ENTITY_TOO_SMALL: APIErrorCode = APIErrorCode(3);
pub const ERR_ENTITY_TOO_LARGE: APIErrorCode = APIErrorCode(4);
pub const ERR_POLICY_TOO_LARGE: APIErrorCode = APIErrorCode(5);
pub const ERR_INCOMPLETE_BODY: APIErrorCode = APIErrorCode(6);
pub const ERR_INTERNAL_ERROR: APIErrorCode = APIErrorCode(7);
pub const ERR_INVALID_ACCESS_KEY_ID: APIErrorCode = APIErrorCode(8);
pub const ERR_ACCESS_KEY_DISABLED: APIErrorCode = APIErrorCode(9);
pub const ERR_INVALID_ARGUMENT: APIErrorCode = APIErrorCode(10);
pub const ERR_INVALID_BUCKET_NAME: APIErrorCode = APIErrorCode(11);
pub const ERR_INVALID_DIGEST: APIErrorCode = APIErrorCode(12);
pub const ERR_INVALID_RANGE: APIErrorCode = APIErrorCode(13);
pub const ERR_INVALID_RANGE_PART_NUMBER: APIErrorCode = APIErrorCode(14);
pub const ERR_INVALID_COPY_PART_RANGE: APIErrorCode = APIErrorCode(15);
pub const ERR_INVALID_COPY_PART_RANGE_SOURCE: APIErrorCode = APIErrorCode(16);
pub const ERR_INVALID_MAX_KEYS: APIErrorCode = APIErrorCode(17);
pub const ERR_INVALID_ENCODING_METHOD: APIErrorCode = APIErrorCode(18);
pub const ERR_INVALID_MAX_UPLOADS: APIErrorCode = APIErrorCode(19);
pub const ERR_INVALID_MAX_PARTS: APIErrorCode = APIErrorCode(20);
pub const ERR_INVALID_PART_NUMBER_MARKER: APIErrorCode = APIErrorCode(21);
pub const ERR_INVALID_PART_NUMBER: APIErrorCode = APIErrorCode(22);
pub(crate) const ERR_INVALID_REQUEST_BODY: APIErrorCode = APIErrorCode(23);
pub const ERR_INVALID_COPY_SOURCE: APIErrorCode = APIErrorCode(24);
pub const ERR_INVALID_METADATA_DIRECTIVE: APIErrorCode = APIErrorCode(25);
pub const ERR_INVALID_COPY_DEST: APIErrorCode = APIErrorCode(26);
pub(crate) const ERR_INVALID_POLICY_DOCUMENT: APIErrorCode = APIErrorCode(27);
pub const ERR_INVALID_OBJECT_STATE: APIErrorCode = APIErrorCode(28);
pub const ERR_MALFORMED_XML: APIErrorCode = APIErrorCode(29);
pub const ERR_MISSING_CONTENT_LENGTH: APIErrorCode = APIErrorCode(30);
pub const ERR_MISSING_CONTENT_MD5: APIErrorCode = APIErrorCode(31);
pub(crate) const ERR_MISSING_REQUEST_BODY_ERROR: APIErrorCode = APIErrorCode(32);
pub(crate) const ERR_MISSING_SECURITY_HEADER: APIErrorCode = APIErrorCode(33);
pub const ERR_NO_SUCH_BUCKET: APIErrorCode = APIErrorCode(34);
pub const ERR_NO_SUCH_BUCKET_POLICY: APIErrorCode = APIErrorCode(35);
pub(crate) const ERR_NO_SUCH_BUCKET_LIFECYCLE: APIErrorCode = APIErrorCode(36);
pub const ERR_NO_SUCH_LIFECYCLE_CONFIGURATION: APIErrorCode = APIErrorCode(37);
pub(crate) const ERR_INVALID_LIFECYCLE_WITH_OBJECT_LOCK: APIErrorCode = APIErrorCode(38);
pub const ERR_NO_SUCH_BUCKET_SSE_CONFIG: APIErrorCode = APIErrorCode(39);
pub const ERR_NO_SUCH_CORS_CONFIGURATION: APIErrorCode = APIErrorCode(40);
pub const ERR_NO_SUCH_WEBSITE_CONFIGURATION: APIErrorCode = APIErrorCode(41);
pub const ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR: APIErrorCode = APIErrorCode(42);
pub const ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR: APIErrorCode = APIErrorCode(43);
pub const ERR_REPLICATION_DESTINATION_MISSING_LOCK: APIErrorCode = APIErrorCode(44);
pub const ERR_REMOTE_TARGET_NOT_FOUND_ERROR: APIErrorCode = APIErrorCode(45);
pub const ERR_REPLICATION_REMOTE_CONNECTION_ERROR: APIErrorCode = APIErrorCode(46);
pub const ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR: APIErrorCode = APIErrorCode(47);
pub const ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE: APIErrorCode = APIErrorCode(48);
pub const ERR_BUCKET_REMOTE_ALREADY_EXISTS: APIErrorCode = APIErrorCode(49);
pub const ERR_BUCKET_REMOTE_LABEL_IN_USE: APIErrorCode = APIErrorCode(50);
pub const ERR_BUCKET_REMOTE_ARN_TYPE_INVALID: APIErrorCode = APIErrorCode(51);
pub const ERR_BUCKET_REMOTE_ARN_INVALID: APIErrorCode = APIErrorCode(52);
pub const ERR_BUCKET_REMOTE_REMOVE_DISALLOWED: APIErrorCode = APIErrorCode(53);
pub const ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR: APIErrorCode = APIErrorCode(54);
pub const ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR: APIErrorCode = APIErrorCode(55);
pub const ERR_REPLICATION_NEEDS_VERSIONING_ERROR: APIErrorCode = APIErrorCode(56);
pub(crate) const ERR_REPLICATION_BUCKET_NEEDS_VERSIONING_ERROR: APIErrorCode = APIErrorCode(57);
pub const ERR_REPLICATION_DENY_EDIT_ERROR: APIErrorCode = APIErrorCode(58);
pub const ERR_REMOTE_TARGET_DENY_ADD_ERROR: APIErrorCode = APIErrorCode(59);
pub const ERR_REPLICATION_NO_EXISTING_OBJECTS: APIErrorCode = APIErrorCode(60);
pub const ERR_REPLICATION_VALIDATION_ERROR: APIErrorCode = APIErrorCode(61);
pub const ERR_REPLICATION_PERMISSION_CHECK_ERROR: APIErrorCode = APIErrorCode(62);
pub const ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS: APIErrorCode = APIErrorCode(63);
pub const ERR_NO_SUCH_KEY: APIErrorCode = APIErrorCode(64);
pub const ERR_NO_SUCH_UPLOAD: APIErrorCode = APIErrorCode(65);
pub const ERR_INVALID_VERSION_ID: APIErrorCode = APIErrorCode(66);
pub const ERR_NO_SUCH_VERSION: APIErrorCode = APIErrorCode(67);
pub const ERR_NOT_IMPLEMENTED: APIErrorCode = APIErrorCode(68);
pub const ERR_PRECONDITION_FAILED: APIErrorCode = APIErrorCode(69);
pub const ERR_REQUEST_TIME_TOO_SKEWED: APIErrorCode = APIErrorCode(70);
pub const ERR_SIGNATURE_DOES_NOT_MATCH: APIErrorCode = APIErrorCode(71);
pub const ERR_METHOD_NOT_ALLOWED: APIErrorCode = APIErrorCode(72);
pub const ERR_INVALID_PART: APIErrorCode = APIErrorCode(73);
pub const ERR_INVALID_PART_ORDER: APIErrorCode = APIErrorCode(74);
pub const ERR_MISSING_PART: APIErrorCode = APIErrorCode(75);
pub const ERR_AUTHORIZATION_HEADER_MALFORMED: APIErrorCode = APIErrorCode(76);
pub const ERR_MALFORMED_POST_REQUEST: APIErrorCode = APIErrorCode(77);
pub(crate) const ERR_POST_FILE_REQUIRED: APIErrorCode = APIErrorCode(78);
pub const ERR_SIGNATURE_VERSION_NOT_SUPPORTED: APIErrorCode = APIErrorCode(79);
pub const ERR_BUCKET_NOT_EMPTY: APIErrorCode = APIErrorCode(80);
pub const ERR_ALL_ACCESS_DISABLED: APIErrorCode = APIErrorCode(81);
pub const ERR_POLICY_INVALID_VERSION: APIErrorCode = APIErrorCode(82);
pub(crate) const ERR_MISSING_FIELDS: APIErrorCode = APIErrorCode(83);
pub(crate) const ERR_MISSING_CRED_TAG: APIErrorCode = APIErrorCode(84);
pub(crate) const ERR_CRED_MALFORMED: APIErrorCode = APIErrorCode(85);
pub const ERR_INVALID_REGION: APIErrorCode = APIErrorCode(86);
pub const ERR_INVALID_SERVICE_S3: APIErrorCode = APIErrorCode(87);
pub const ERR_INVALID_SERVICE_STS: APIErrorCode = APIErrorCode(88);
pub(crate) const ERR_INVALID_REQUEST_VERSION: APIErrorCode = APIErrorCode(89);
pub(crate) const ERR_MISSING_SIGN_TAG: APIErrorCode = APIErrorCode(90);
pub(crate) const ERR_MISSING_SIGN_HEADERS_TAG: APIErrorCode = APIErrorCode(91);
pub const ERR_MALFORMED_DATE: APIErrorCode = APIErrorCode(92);
pub(crate) const ERR_MALFORMED_PRESIGNED_DATE: APIErrorCode = APIErrorCode(93);
pub(crate) const ERR_MALFORMED_CREDENTIAL_DATE: APIErrorCode = APIErrorCode(94);
pub(crate) const ERR_MALFORMED_EXPIRES: APIErrorCode = APIErrorCode(95);
pub(crate) const ERR_NEGATIVE_EXPIRES: APIErrorCode = APIErrorCode(96);
pub(crate) const ERR_AUTH_HEADER_EMPTY: APIErrorCode = APIErrorCode(97);
pub(crate) const ERR_EXPIRED_PRESIGN_REQUEST: APIErrorCode = APIErrorCode(98);
pub(crate) const ERR_REQUEST_NOT_READY_YET: APIErrorCode = APIErrorCode(99);
pub const ERR_UNSIGNED_HEADERS: APIErrorCode = APIErrorCode(100);
pub const ERR_MISSING_DATE_HEADER: APIErrorCode = APIErrorCode(101);
pub(crate) const ERR_INVALID_QUERY_SIGNATURE_ALGO: APIErrorCode = APIErrorCode(102);
pub(crate) const ERR_INVALID_QUERY_PARAMS: APIErrorCode = APIErrorCode(103);
pub const ERR_BUCKET_ALREADY_OWNED_BY_YOU: APIErrorCode = APIErrorCode(104);
pub(crate) const ERR_INVALID_DURATION: APIErrorCode = APIErrorCode(105);
pub const ERR_BUCKET_ALREADY_EXISTS: APIErrorCode = APIErrorCode(106);
pub const ERR_METADATA_TOO_LARGE: APIErrorCode = APIErrorCode(107);
pub const ERR_UNSUPPORTED_METADATA: APIErrorCode = APIErrorCode(108);
pub(crate) const ERR_UNSUPPORTED_HOST_HEADER: APIErrorCode = APIErrorCode(109);
pub(crate) const ERR_MAXIMUM_EXPIRES: APIErrorCode = APIErrorCode(110);
pub const ERR_SLOW_DOWN_READ: APIErrorCode = APIErrorCode(111);
pub const ERR_SLOW_DOWN_WRITE: APIErrorCode = APIErrorCode(112);
pub const ERR_MAX_VERSIONS_EXCEEDED: APIErrorCode = APIErrorCode(113);
pub(crate) const ERR_INVALID_PREFIX_MARKER: APIErrorCode = APIErrorCode(114);
pub const ERR_BAD_REQUEST: APIErrorCode = APIErrorCode(115);
pub const ERR_KEY_TOO_LONG_ERROR: APIErrorCode = APIErrorCode(116);
pub const ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION: APIErrorCode = APIErrorCode(117);
pub const ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND: APIErrorCode = APIErrorCode(118);
pub const ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED: APIErrorCode = APIErrorCode(119);
pub const ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION: APIErrorCode = APIErrorCode(120);
pub const ERR_OBJECT_LOCKED: APIErrorCode = APIErrorCode(121);
pub const ERR_INVALID_RETENTION_DATE: APIErrorCode = APIErrorCode(122);
pub const ERR_PAST_OBJECT_LOCK_RETAIN_DATE: APIErrorCode = APIErrorCode(123);
pub const ERR_UNKNOWN_WORM_MODE_DIRECTIVE: APIErrorCode = APIErrorCode(124);
pub const ERR_BUCKET_TAGGING_NOT_FOUND: APIErrorCode = APIErrorCode(125);
pub const ERR_OBJECT_LOCK_INVALID_HEADERS: APIErrorCode = APIErrorCode(126);
pub const ERR_INVALID_TAG_DIRECTIVE: APIErrorCode = APIErrorCode(127);
pub(crate) const ERR_POLICY_ALREADY_ATTACHED: APIErrorCode = APIErrorCode(128);
pub(crate) const ERR_POLICY_NOT_ATTACHED: APIErrorCode = APIErrorCode(129);
pub const ERR_EXCESS_DATA: APIErrorCode = APIErrorCode(130);
pub const ERR_POLICY_INVALID_NAME: APIErrorCode = APIErrorCode(131);
pub const ERR_NO_TOKEN_REVOKE_TYPE: APIErrorCode = APIErrorCode(132);
pub const ERR_ADMIN_OPEN_ID_NOT_ENABLED: APIErrorCode = APIErrorCode(133);
pub const ERR_ADMIN_NO_SUCH_ACCESS_KEY: APIErrorCode = APIErrorCode(134);
    // Add new error codes here.

    // SSE-S3/SSE-KMS related API errors
pub const ERR_INVALID_ENCRYPTION_METHOD: APIErrorCode = APIErrorCode(135);
pub const ERR_INVALID_ENCRYPTION_KEY_ID: APIErrorCode = APIErrorCode(136);

    // Server-Side-Encryption (with Customer provided key) related API errors.
pub const ERR_INSECURE_SSE_CUSTOMER_REQUEST: APIErrorCode = APIErrorCode(137);
pub const ERR_SSE_MULTIPART_ENCRYPTED: APIErrorCode = APIErrorCode(138);
pub const ERR_SSE_ENCRYPTED_OBJECT: APIErrorCode = APIErrorCode(139);
pub const ERR_INVALID_ENCRYPTION_PARAMETERS: APIErrorCode = APIErrorCode(140);
pub const ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC: APIErrorCode = APIErrorCode(141);

pub const ERR_INVALID_SSE_CUSTOMER_ALGORITHM: APIErrorCode = APIErrorCode(142);
pub(crate) const ERR_INVALID_SSE_CUSTOMER_KEY: APIErrorCode = APIErrorCode(143);
pub const ERR_MISSING_SSE_CUSTOMER_KEY: APIErrorCode = APIErrorCode(144);
pub const ERR_MISSING_SSE_CUSTOMER_KEY_MD5: APIErrorCode = APIErrorCode(145);
pub const ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH: APIErrorCode = APIErrorCode(146);
pub const ERR_INVALID_SSE_CUSTOMER_PARAMETERS: APIErrorCode = APIErrorCode(147);
pub const ERR_INCOMPATIBLE_ENCRYPTION_METHOD: APIErrorCode = APIErrorCode(148);
pub const ERR_KMS_NOT_CONFIGURED: APIErrorCode = APIErrorCode(149);
pub const ERR_KMS_KEY_NOT_FOUND_EXCEPTION: APIErrorCode = APIErrorCode(150);
pub const ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED: APIErrorCode = APIErrorCode(151);

pub const ERR_NO_ACCESS_KEY: APIErrorCode = APIErrorCode(152);
pub const ERR_INVALID_TOKEN: APIErrorCode = APIErrorCode(153);

    // Bucket notification related errors.
pub const ERR_EVENT_NOTIFICATION: APIErrorCode = APIErrorCode(154);
pub const ERR_ARN_NOTIFICATION: APIErrorCode = APIErrorCode(155);
pub const ERR_REGION_NOTIFICATION: APIErrorCode = APIErrorCode(156);
pub const ERR_OVERLAPPING_FILTER_NOTIFICATION: APIErrorCode = APIErrorCode(157);
pub const ERR_FILTER_NAME_INVALID: APIErrorCode = APIErrorCode(158);
pub const ERR_FILTER_NAME_PREFIX: APIErrorCode = APIErrorCode(159);
pub const ERR_FILTER_NAME_SUFFIX: APIErrorCode = APIErrorCode(160);
pub const ERR_FILTER_VALUE_INVALID: APIErrorCode = APIErrorCode(161);
pub const ERR_OVERLAPPING_CONFIGS: APIErrorCode = APIErrorCode(162);
pub const ERR_UNSUPPORTED_NOTIFICATION: APIErrorCode = APIErrorCode(163);

    // S3 extended errors.
pub const ERR_CONTENT_SHA256_MISMATCH: APIErrorCode = APIErrorCode(164);
pub const ERR_CONTENT_CHECKSUM_MISMATCH: APIErrorCode = APIErrorCode(165);

    // Add new extended error codes here.

    // s3.lite extended errors.
pub const ERR_STORAGE_FULL: APIErrorCode = APIErrorCode(166);
pub const ERR_REQUEST_BODY_PARSE: APIErrorCode = APIErrorCode(167);
pub const ERR_OBJECT_EXISTS_AS_DIRECTORY: APIErrorCode = APIErrorCode(168);
pub const ERR_INVALID_OBJECT_NAME: APIErrorCode = APIErrorCode(169);
pub const ERR_INVALID_OBJECT_NAME_PREFIX_SLASH: APIErrorCode = APIErrorCode(170);
pub const ERR_INVALID_RESOURCE_NAME: APIErrorCode = APIErrorCode(171);
pub(crate) const ERR_INVALID_LIFECYCLE_QUERY_PARAMETER: APIErrorCode = APIErrorCode(172);
pub const ERR_SERVER_NOT_INITIALIZED: APIErrorCode = APIErrorCode(173);
pub const ERR_BUCKET_METADATA_NOT_INITIALIZED: APIErrorCode = APIErrorCode(174);
pub const ERR_REQUEST_TIMEDOUT: APIErrorCode = APIErrorCode(175);
pub const ERR_CLIENT_DISCONNECTED: APIErrorCode = APIErrorCode(176);
pub const ERR_TOO_MANY_REQUESTS: APIErrorCode = APIErrorCode(177);
pub const ERR_INVALID_REQUEST: APIErrorCode = APIErrorCode(178);
pub const ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR: APIErrorCode = APIErrorCode(179);
    // s3.lite storage class error codes
pub const ERR_INVALID_STORAGE_CLASS: APIErrorCode = APIErrorCode(180);
pub const ERR_BACKEND_DOWN: APIErrorCode = APIErrorCode(181);
    // Add new extended error codes here.
    // Please open a https://issues before adding
    // new error codes here.

pub(crate) const ERR_MALFORMED_JSON: APIErrorCode = APIErrorCode(182);
pub const ERR_ADMIN_NO_SUCH_USER: APIErrorCode = APIErrorCode(183);
pub const ERR_ADMIN_NO_SUCH_USER_LDAP_WARN: APIErrorCode = APIErrorCode(184);
pub const ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME: APIErrorCode = APIErrorCode(185);
pub const ERR_ADMIN_NO_SUCH_GROUP: APIErrorCode = APIErrorCode(186);
pub const ERR_ADMIN_GROUP_NOT_EMPTY: APIErrorCode = APIErrorCode(187);
pub(crate) const ERR_ADMIN_GROUP_DISABLED: APIErrorCode = APIErrorCode(188);
pub const ERR_ADMIN_INVALID_GROUP_NAME: APIErrorCode = APIErrorCode(189);
pub const ERR_ADMIN_NO_SUCH_JOB: APIErrorCode = APIErrorCode(190);
pub const ERR_ADMIN_NO_SUCH_POLICY: APIErrorCode = APIErrorCode(191);
pub const ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED: APIErrorCode = APIErrorCode(192);
pub const ERR_ADMIN_INVALID_ARGUMENT: APIErrorCode = APIErrorCode(193);
pub const ERR_ADMIN_INVALID_ACCESS_KEY: APIErrorCode = APIErrorCode(194);
pub const ERR_ADMIN_INVALID_SECRET_KEY: APIErrorCode = APIErrorCode(195);
pub const ERR_ADMIN_CONFIG_NO_QUORUM: APIErrorCode = APIErrorCode(196);
pub const ERR_ADMIN_CONFIG_TOO_LARGE: APIErrorCode = APIErrorCode(197);
pub const ERR_ADMIN_CONFIG_BAD_JSON: APIErrorCode = APIErrorCode(198);
pub const ERR_ADMIN_NO_SUCH_CONFIG_TARGET: APIErrorCode = APIErrorCode(199);
pub const ERR_ADMIN_CONFIG_ENV_OVERRIDDEN: APIErrorCode = APIErrorCode(200);
pub(crate) const ERR_ADMIN_CONFIG_DUPLICATE_KEYS: APIErrorCode = APIErrorCode(201);
pub const ERR_ADMIN_CONFIG_INVALID_IDP_TYPE: APIErrorCode = APIErrorCode(202);
pub const ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME: APIErrorCode = APIErrorCode(203);
pub const ERR_ADMIN_CONFIG_LDAP_VALIDATION: APIErrorCode = APIErrorCode(204);
pub const ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS: APIErrorCode = APIErrorCode(205);
pub const ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST: APIErrorCode = APIErrorCode(206);
pub(crate) const ERR_INSECURE_CLIENT_REQUEST: APIErrorCode = APIErrorCode(207);
pub const ERR_OBJECT_TAMPERED: APIErrorCode = APIErrorCode(208);
pub const ERR_ADMIN_LDAP_NOT_ENABLED: APIErrorCode = APIErrorCode(209);

    // Site-Replication errors
pub const ERR_SITE_REPLICATION_INVALID_REQUEST: APIErrorCode = APIErrorCode(210);
pub const ERR_SITE_REPLICATION_PEER_RESP: APIErrorCode = APIErrorCode(211);
pub const ERR_SITE_REPLICATION_BACKEND_ISSUE: APIErrorCode = APIErrorCode(212);
pub const ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR: APIErrorCode = APIErrorCode(213);
pub const ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR: APIErrorCode = APIErrorCode(214);
pub const ERR_SITE_REPLICATION_BUCKET_META_ERROR: APIErrorCode = APIErrorCode(215);
pub const ERR_SITE_REPLICATION_IAM_ERROR: APIErrorCode = APIErrorCode(216);
pub const ERR_SITE_REPLICATION_CONFIG_MISSING: APIErrorCode = APIErrorCode(217);
pub const ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH: APIErrorCode = APIErrorCode(218);

    // Pool rebalance errors
pub const ERR_ADMIN_REBALANCE_ALREADY_STARTED: APIErrorCode = APIErrorCode(219);
pub const ERR_ADMIN_REBALANCE_NOT_STARTED: APIErrorCode = APIErrorCode(220);

    // Bucket Quota error codes
pub const ERR_ADMIN_BUCKET_QUOTA_EXCEEDED: APIErrorCode = APIErrorCode(221);
pub const ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION: APIErrorCode = APIErrorCode(222);

pub(crate) const ERR_HEAL_NOT_IMPLEMENTED: APIErrorCode = APIErrorCode(223);
pub(crate) const ERR_HEAL_NO_SUCH_PROCESS: APIErrorCode = APIErrorCode(224);
pub const ERR_HEAL_INVALID_CLIENT_TOKEN: APIErrorCode = APIErrorCode(225);
pub const ERR_HEAL_MISSING_BUCKET: APIErrorCode = APIErrorCode(226);
pub const ERR_HEAL_ALREADY_RUNNING: APIErrorCode = APIErrorCode(227);
pub const ERR_HEAL_OVERLAPPING_PATHS: APIErrorCode = APIErrorCode(228);
pub const ERR_INCORRECT_CONTINUATION_TOKEN: APIErrorCode = APIErrorCode(229);

    // S3 Select Errors
pub const ERR_EMPTY_REQUEST_BODY: APIErrorCode = APIErrorCode(230);
pub(crate) const ERR_UNSUPPORTED_FUNCTION: APIErrorCode = APIErrorCode(231);
pub(crate) const ERR_INVALID_EXPRESSION_TYPE: APIErrorCode = APIErrorCode(232);
pub const ERR_BUSY: APIErrorCode = APIErrorCode(233);
pub(crate) const ERR_UNAUTHORIZED_ACCESS: APIErrorCode = APIErrorCode(234);
pub(crate) const ERR_EXPRESSION_TOO_LONG: APIErrorCode = APIErrorCode(235);
pub(crate) const ERR_ILLEGAL_SQL_FUNCTION_ARGUMENT: APIErrorCode = APIErrorCode(236);
pub(crate) const ERR_INVALID_KEY_PATH: APIErrorCode = APIErrorCode(237);
pub(crate) const ERR_INVALID_COMPRESSION_FORMAT: APIErrorCode = APIErrorCode(238);
pub(crate) const ERR_INVALID_FILE_HEADER_INFO: APIErrorCode = APIErrorCode(239);
pub(crate) const ERR_INVALID_JSON_TYPE: APIErrorCode = APIErrorCode(240);
pub(crate) const ERR_INVALID_QUOTE_FIELDS: APIErrorCode = APIErrorCode(241);
pub(crate) const ERR_INVALID_REQUEST_PARAMETER: APIErrorCode = APIErrorCode(242);
pub(crate) const ERR_INVALID_DATA_TYPE: APIErrorCode = APIErrorCode(243);
pub(crate) const ERR_INVALID_TEXT_ENCODING: APIErrorCode = APIErrorCode(244);
pub(crate) const ERR_INVALID_DATA_SOURCE: APIErrorCode = APIErrorCode(245);
pub(crate) const ERR_INVALID_TABLE_ALIAS: APIErrorCode = APIErrorCode(246);
pub(crate) const ERR_MISSING_REQUIRED_PARAMETER: APIErrorCode = APIErrorCode(247);
pub(crate) const ERR_OBJECT_SERIALIZATION_CONFLICT: APIErrorCode = APIErrorCode(248);
pub(crate) const ERR_UNSUPPORTED_SQL_OPERATION: APIErrorCode = APIErrorCode(249);
pub(crate) const ERR_UNSUPPORTED_SQL_STRUCTURE: APIErrorCode = APIErrorCode(250);
pub(crate) const ERR_UNSUPPORTED_SYNTAX: APIErrorCode = APIErrorCode(251);
pub const ERR_UNSUPPORTED_RANGE_HEADER: APIErrorCode = APIErrorCode(252);
pub(crate) const ERR_LEXER_INVALID_CHAR: APIErrorCode = APIErrorCode(253);
pub(crate) const ERR_LEXER_INVALID_OPERATOR: APIErrorCode = APIErrorCode(254);
pub(crate) const ERR_LEXER_INVALID_LITERAL: APIErrorCode = APIErrorCode(255);
pub(crate) const ERR_LEXER_INVALID_ION_LITERAL: APIErrorCode = APIErrorCode(256);
pub(crate) const ERR_PARSE_EXPECTED_DATE_PART: APIErrorCode = APIErrorCode(257);
pub(crate) const ERR_PARSE_EXPECTED_KEYWORD: APIErrorCode = APIErrorCode(258);
pub(crate) const ERR_PARSE_EXPECTED_TOKEN_TYPE: APIErrorCode = APIErrorCode(259);
pub(crate) const ERR_PARSE_EXPECTED2_TOKEN_TYPES: APIErrorCode = APIErrorCode(260);
pub(crate) const ERR_PARSE_EXPECTED_NUMBER: APIErrorCode = APIErrorCode(261);
pub(crate) const ERR_PARSE_EXPECTED_RIGHT_PAREN_BUILTIN_FUNCTION_CALL: APIErrorCode = APIErrorCode(262);
pub(crate) const ERR_PARSE_EXPECTED_TYPE_NAME: APIErrorCode = APIErrorCode(263);
pub(crate) const ERR_PARSE_EXPECTED_WHEN_CLAUSE: APIErrorCode = APIErrorCode(264);
pub(crate) const ERR_PARSE_UNSUPPORTED_TOKEN: APIErrorCode = APIErrorCode(265);
pub(crate) const ERR_PARSE_UNSUPPORTED_LITERALS_GROUP_BY: APIErrorCode = APIErrorCode(266);
pub(crate) const ERR_PARSE_EXPECTED_MEMBER: APIErrorCode = APIErrorCode(267);
pub(crate) const ERR_PARSE_UNSUPPORTED_SELECT: APIErrorCode = APIErrorCode(268);
pub(crate) const ERR_PARSE_UNSUPPORTED_CASE: APIErrorCode = APIErrorCode(269);
pub(crate) const ERR_PARSE_UNSUPPORTED_CASE_CLAUSE: APIErrorCode = APIErrorCode(270);
pub(crate) const ERR_PARSE_UNSUPPORTED_ALIAS: APIErrorCode = APIErrorCode(271);
pub(crate) const ERR_PARSE_UNSUPPORTED_SYNTAX: APIErrorCode = APIErrorCode(272);
pub(crate) const ERR_PARSE_UNKNOWN_OPERATOR: APIErrorCode = APIErrorCode(273);
pub(crate) const ERR_PARSE_MISSING_IDENT_AFTER_AT: APIErrorCode = APIErrorCode(274);
pub(crate) const ERR_PARSE_UNEXPECTED_OPERATOR: APIErrorCode = APIErrorCode(275);
pub(crate) const ERR_PARSE_UNEXPECTED_TERM: APIErrorCode = APIErrorCode(276);
pub(crate) const ERR_PARSE_UNEXPECTED_TOKEN: APIErrorCode = APIErrorCode(277);
pub(crate) const ERR_PARSE_UNEXPECTED_KEYWORD: APIErrorCode = APIErrorCode(278);
pub(crate) const ERR_PARSE_EXPECTED_EXPRESSION: APIErrorCode = APIErrorCode(279);
pub(crate) const ERR_PARSE_EXPECTED_LEFT_PAREN_AFTER_CAST: APIErrorCode = APIErrorCode(280);
pub(crate) const ERR_PARSE_EXPECTED_LEFT_PAREN_VALUE_CONSTRUCTOR: APIErrorCode = APIErrorCode(281);
pub(crate) const ERR_PARSE_EXPECTED_LEFT_PAREN_BUILTIN_FUNCTION_CALL: APIErrorCode = APIErrorCode(282);
pub(crate) const ERR_PARSE_EXPECTED_ARGUMENT_DELIMITER: APIErrorCode = APIErrorCode(283);
pub(crate) const ERR_PARSE_CAST_ARITY: APIErrorCode = APIErrorCode(284);
pub(crate) const ERR_PARSE_INVALID_TYPE_PARAM: APIErrorCode = APIErrorCode(285);
pub(crate) const ERR_PARSE_EMPTY_SELECT: APIErrorCode = APIErrorCode(286);
pub(crate) const ERR_PARSE_SELECT_MISSING_FROM: APIErrorCode = APIErrorCode(287);
pub(crate) const ERR_PARSE_EXPECTED_IDENT_FOR_GROUP_NAME: APIErrorCode = APIErrorCode(288);
pub(crate) const ERR_PARSE_EXPECTED_IDENT_FOR_ALIAS: APIErrorCode = APIErrorCode(289);
pub(crate) const ERR_PARSE_UNSUPPORTED_CALL_WITH_STAR: APIErrorCode = APIErrorCode(290);
pub(crate) const ERR_PARSE_NON_UNARY_AGGREGATE_FUNCTION_CALL: APIErrorCode = APIErrorCode(291);
pub(crate) const ERR_PARSE_MALFORMED_JOIN: APIErrorCode = APIErrorCode(292);
pub(crate) const ERR_PARSE_EXPECTED_IDENT_FOR_AT: APIErrorCode = APIErrorCode(293);
pub(crate) const ERR_PARSE_ASTERISK_IS_NOT_ALONE_IN_SELECT_LIST: APIErrorCode = APIErrorCode(294);
pub(crate) const ERR_PARSE_CANNOT_MIX_SQB_AND_WILDCARD_IN_SELECT_LIST: APIErrorCode = APIErrorCode(295);

pub(crate) const ERR_PARSE_INVALID_CONTEXT_FOR_WILDCARD_IN_SELECT_LIST: APIErrorCode = APIErrorCode(296);
pub(crate) const ERR_INCORRECT_SQL_FUNCTION_ARGUMENT_TYPE: APIErrorCode = APIErrorCode(297);
pub(crate) const ERR_VALUE_PARSE_FAILURE: APIErrorCode = APIErrorCode(298);
pub(crate) const ERR_EVALUATOR_INVALID_ARGUMENTS: APIErrorCode = APIErrorCode(299);
pub(crate) const ERR_INTEGER_OVERFLOW: APIErrorCode = APIErrorCode(300);
pub(crate) const ERR_LIKE_INVALID_INPUTS: APIErrorCode = APIErrorCode(301);
pub(crate) const ERR_CAST_FAILED: APIErrorCode = APIErrorCode(302);
pub(crate) const ERR_INVALID_CAST: APIErrorCode = APIErrorCode(303);
pub(crate) const ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN: APIErrorCode = APIErrorCode(304);
pub(crate) const ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL_FOR_PARSING: APIErrorCode = APIErrorCode(305);
pub(crate) const ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_DUPLICATE_FIELDS: APIErrorCode = APIErrorCode(306);
pub(crate) const ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_HOUR_CLOCK_AM_PM_MISMATCH: APIErrorCode = APIErrorCode(307);
pub(crate) const ERR_EVALUATOR_UNTERMINATED_TIMESTAMP_FORMAT_PATTERN_TOKEN: APIErrorCode = APIErrorCode(308);
pub(crate) const ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_TOKEN: APIErrorCode = APIErrorCode(309);
pub(crate) const ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL: APIErrorCode = APIErrorCode(310);
pub(crate) const ERR_EVALUATOR_BINDING_DOES_NOT_EXIST: APIErrorCode = APIErrorCode(311);
pub(crate) const ERR_MISSING_HEADERS: APIErrorCode = APIErrorCode(312);
pub(crate) const ERR_INVALID_COLUMN_INDEX: APIErrorCode = APIErrorCode(313);

pub(crate) const ERR_ADMIN_CONFIG_NOTIFICATION_TARGETS_FAILED: APIErrorCode = APIErrorCode(314);
pub(crate) const ERR_ADMIN_PROFILER_NOT_ENABLED: APIErrorCode = APIErrorCode(315);
pub const ERR_INVALID_DECOMPRESSED_SIZE: APIErrorCode = APIErrorCode(316);
pub const ERR_ADD_USER_INVALID_ARGUMENT: APIErrorCode = APIErrorCode(317);
pub(crate) const ERR_ADD_USER_VALID_UTF: APIErrorCode = APIErrorCode(318);
pub const ERR_ADMIN_RESOURCE_INVALID_ARGUMENT: APIErrorCode = APIErrorCode(319);
pub(crate) const ERR_ADMIN_ACCOUNT_NOT_ELIGIBLE: APIErrorCode = APIErrorCode(320);
pub(crate) const ERR_ACCOUNT_NOT_ELIGIBLE: APIErrorCode = APIErrorCode(321);
pub const ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND: APIErrorCode = APIErrorCode(322);
pub(crate) const ERR_POST_POLICY_CONDITION_INVALID_FORMAT: APIErrorCode = APIErrorCode(323);

pub const ERR_INVALID_CHECKSUM: APIErrorCode = APIErrorCode(324);

    // Lambda functions
pub(crate) const ERR_LAMBDA_ARN_INVALID: APIErrorCode = APIErrorCode(325);
pub(crate) const ERR_LAMBDA_ARN_NOT_FOUND: APIErrorCode = APIErrorCode(326);

    // New Codes for GetObjectAttributes and GetObjectVersionAttributes
pub const ERR_INVALID_ATTRIBUTE_NAME: APIErrorCode = APIErrorCode(327);

pub const ERR_ADMIN_NO_ACCESS_KEY: APIErrorCode = APIErrorCode(328);
pub const ERR_ADMIN_NO_SECRET_KEY: APIErrorCode = APIErrorCode(329);

pub const ERR_IAM_NOT_INITIALIZED: APIErrorCode = APIErrorCode(330);
pub(crate) const ERR_MULTIPART_LISTING_LEGACY: APIErrorCode = APIErrorCode(331); // Reserved: legacy uploads no longer block listing.
pub const ERR_MULTIPART_LISTING_IDENTITY: APIErrorCode = APIErrorCode(332);
pub const ERR_SLOW_DOWN: APIErrorCode = APIErrorCode(333);

pub const API_ERR_CODE_END: APIErrorCode = APIErrorCode(334); // This is used only for the testing code

#[derive(Debug, Clone, Default)]
pub struct ErrorCodeMap(pub HashMap<APIErrorCode, APIError>);

impl std::ops::Deref for ErrorCodeMap {
    type Target = HashMap<APIErrorCode, APIError>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl ErrorCodeMap {
    /// The `APIError` of `errCode` (`ErrInternalError` when the code has no entry), the description extended with `err`
    /// when given. When `region` is not empty the malformed-authorization-header description names the expected region.
    /// The root crate's `ToAPIErr` / `ToAPIErrWithErr` call this with the configured site region.
    pub fn to_api_err_with_region(&self, err_code: APIErrorCode, err: Option<&Error>, region: &str) -> APIError {
        let mut api_err = match self.get(&err_code) {
            Some(error) => error.clone(),
            None => self.get(&ERR_INTERNAL_ERROR).cloned().unwrap_or_default(),
        };
        if let Some(err) = err {
            api_err.description = format!("{} ({})", api_err.description, err);
        }
        if region != ""
            && err_code == ERR_AUTHORIZATION_HEADER_MALFORMED {
                api_err.description = format!("The authorization header is malformed; the region is wrong; expecting '{}'.", region);
                return api_err;
            }
        api_err
    }
}

// maxEConfigJSONSize - max size of an encrypted admin config JSON body (Go `cmd/admin-handlers.go`; used by the
// ErrAdminConfigTooLarge description below, `cmd::admin_handlers` re-exports it).
pub const MAX_E_CONFIG_JSON_SIZE: usize = 262272;

// error code to APIError structure, these fields carry respective
// descriptions for all the error responses.
pub static ERROR_CODES: LazyLock<ErrorCodeMap> = LazyLock::new(|| {
    let mut errors: HashMap<APIErrorCode, APIError> = HashMap::new();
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
        code: "XMinioAdminRemoteTargetNotFoundError".to_string(),
        description: "The remote target does not exist".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_REMOTE_CONNECTION_ERROR, APIError {
        code: "XMinioAdminReplicationRemoteConnectionError".to_string(),
        description: "Remote service connection error".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR, APIError {
        code: "XMinioAdminReplicationBandwidthLimitError".to_string(),
        description: "Bandwidth limit for remote target must be at least 100MBps".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_NO_EXISTING_OBJECTS, APIError {
        code: "XMinioReplicationNoExistingObjects".to_string(),
        description: "No matching ExistingObjects rule enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REMOTE_TARGET_DENY_ADD_ERROR, APIError {
        code: "XMinioAdminRemoteTargetDenyAdd".to_string(),
        description: "Cannot add remote target endpoint since this server is in a cluster replication setup".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_REPLICATION_DENY_EDIT_ERROR, APIError {
        code: "XMinioReplicationDenyEdit".to_string(),
        description: "Cannot alter local replication config since this server is in a cluster replication setup".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE, APIError {
        code: "XMinioAdminRemoteIdenticalToSource".to_string(),
        description: "The remote target cannot be identical to source".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ALREADY_EXISTS, APIError {
        code: "XMinioAdminBucketRemoteAlreadyExists".to_string(),
        description: "The remote target already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_LABEL_IN_USE, APIError {
        code: "XMinioAdminBucketRemoteLabelInUse".to_string(),
        description: "The remote target with this label already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_REMOVE_DISALLOWED, APIError {
        code: "XMinioAdminRemoteRemoveDisallowed".to_string(),
        description: "This ARN is in use by an existing configuration".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ARN_TYPE_INVALID, APIError {
        code: "XMinioAdminRemoteARNTypeInvalid".to_string(),
        description: "The bucket remote ARN type is not valid".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_BUCKET_REMOTE_ARN_INVALID, APIError {
        code: "XMinioAdminRemoteArnInvalid".to_string(),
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
        description: "X-Minio-Source-Replication-Check cannot be specified in request. Request cannot be completed".to_string(),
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
        code: "XMinioAdminNoSuchAccessKey".to_string(),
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
        code: "XMinioStorageFull".to_string(),
        description: "Storage backend has reached its minimum free drive threshold. Please delete a few objects to proceed.".to_string(),
        http_status_code: http_status(StatusCode::INSUFFICIENT_STORAGE),
        ..Default::default()
    });
    errors.insert(ERR_REQUEST_BODY_PARSE, APIError {
        code: "XMinioRequestBodyParse".to_string(),
        description: "The request body failed to parse.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_EXISTS_AS_DIRECTORY, APIError {
        code: "XMinioObjectExistsAsDirectory".to_string(),
        description: "Object name already exists as a directory.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_OBJECT_NAME, APIError {
        code: "XMinioInvalidObjectName".to_string(),
        description: "Object name contains unsupported characters.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_OBJECT_NAME_PREFIX_SLASH, APIError {
        code: "XMinioInvalidObjectName".to_string(),
        description: "Object name contains a leading slash.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_RESOURCE_NAME, APIError {
        code: "XMinioInvalidResourceName".to_string(),
        description: "Resource name contains bad components such as \"..\" or \".\".".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_SERVER_NOT_INITIALIZED, APIError {
        code: "XMinioServerNotInitialized".to_string(),
        description: "Server not initialized yet, please try again.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_IAM_NOT_INITIALIZED, APIError {
        code: "XMinioIAMNotInitialized".to_string(),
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
        code: "XMinioBucketMetadataNotInitialized".to_string(),
        description: "Bucket metadata not initialized yet, please try again.".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_MALFORMED_JSON, APIError {
        code: "XMinioMalformedJSON".to_string(),
        description: "The JSON you provided was not well-formed or did not validate against our published format.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_LIFECYCLE_QUERY_PARAMETER, APIError {
        code: "XMinioInvalidLifecycleParameter".to_string(),
        description: "The boolean value provided for withUpdatedAt query parameter was invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_USER, APIError {
        code: "XMinioAdminNoSuchUser".to_string(),
        description: "The specified user does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_USER_LDAP_WARN, APIError {
        code: "XMinioAdminNoSuchUser".to_string(),
        description: "The specified user does not exist. If you meant a user in LDAP, use the LDAP user calls of the admin API".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_GROUP, APIError {
        code: "XMinioAdminNoSuchGroup".to_string(),
        description: "The specified group does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_JOB, APIError {
        code: "XMinioAdminNoSuchJob".to_string(),
        description: "The specified job does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_GROUP_NOT_EMPTY, APIError {
        code: "XMinioAdminGroupNotEmpty".to_string(),
        description: "The specified group is not empty - cannot remove it.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_GROUP_DISABLED, APIError {
        code: "XMinioAdminGroupDisabled".to_string(),
        description: "The specified group is disabled.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_POLICY, APIError {
        code: "XMinioAdminNoSuchPolicy".to_string(),
        description: "The canned policy does not exist.".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED, APIError {
        code: "XMinioAdminPolicyChangeAlreadyApplied".to_string(),
        description: "The specified policy change is already in effect.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    errors.insert(ERR_ADMIN_INVALID_ARGUMENT, APIError {
        code: "XMinioAdminInvalidArgument".to_string(),
        description: "Invalid arguments specified.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_ACCESS_KEY, APIError {
        code: "XMinioAdminInvalidAccessKey".to_string(),
        description: "The access key is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_SECRET_KEY, APIError {
        code: "XMinioAdminInvalidSecretKey".to_string(),
        description: "The secret key is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_ACCESS_KEY, APIError {
        code: "XMinioAdminNoAccessKey".to_string(),
        description: "No access key was provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SECRET_KEY, APIError {
        code: "XMinioAdminNoSecretKey".to_string(),
        description: "No secret key was provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_NO_QUORUM, APIError {
        code: "XMinioAdminConfigNoQuorum".to_string(),
        description: "Configuration update failed because server quorum was not met".to_string(),
        http_status_code: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_TOO_LARGE, APIError {
        code: "XMinioAdminConfigTooLarge".to_string(),
        description: format!("Configuration data provided exceeds the allowed maximum of {} bytes", MAX_E_CONFIG_JSON_SIZE),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_NO_SUCH_CONFIG_TARGET, APIError {
        code: "XMinioAdminNoSuchConfigTarget".to_string(),
        description: "No such named configuration target exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_BAD_JSON, APIError {
        code: "XMinioAdminConfigBadJSON".to_string(),
        description: "JSON configuration provided is of incorrect format".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_ENV_OVERRIDDEN, APIError {
        code: "XMinioAdminConfigEnvOverridden".to_string(),
        description: "Unable to update config via Admin API due to environment variable override".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_DUPLICATE_KEYS, APIError {
        code: "XMinioAdminConfigDuplicateKeys".to_string(),
        description: "JSON configuration provided has objects with duplicate keys".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_INVALID_IDP_TYPE, APIError {
        code: "XMinioAdminConfigInvalidIDPType".to_string(),
        description: format!("Invalid IDP configuration type - must be one of {}", &*s3lite_admin_types::VALID_IDP_CONFIG_TYPES),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME, APIError {
        code: "XMinioAdminConfigLDAPNonDefaultConfigName".to_string(),
        description: "Only a single LDAP configuration is supported - config name must be empty or `_`".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_LDAP_VALIDATION, APIError {
        code: "XMinioAdminConfigLDAPValidation".to_string(),
        description: "LDAP Configuration validation failed".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS, APIError {
        code: "XMinioAdminConfigIDPCfgNameAlreadyExists".to_string(),
        description: "An IDP configuration with the given name already exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST, APIError {
        code: "XMinioAdminConfigIDPCfgNameDoesNotExist".to_string(),
        description: "No such IDP configuration exists".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_CONFIG_NOTIFICATION_TARGETS_FAILED, APIError {
        code: "XMinioAdminNotificationTargetsTestFailed".to_string(),
        description: "Configuration update failed due an unsuccessful attempt to connect to one or more notification servers".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_PROFILER_NOT_ENABLED, APIError {
        code: "XMinioAdminProfilerNotEnabled".to_string(),
        description: "Unable to perform the requested operation because profiling is not enabled".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_BUCKET_QUOTA_EXCEEDED, APIError {
        code: "XMinioAdminBucketQuotaExceeded".to_string(),
        description: "Bucket quota exceeded".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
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
    errors.insert(ERR_INVALID_FILE_HEADER_INFO, APIError {
        code: "InvalidFileHeaderInfo".to_string(),
        description: "The FileHeaderInfo is invalid. Only NONE, USE, and IGNORE are supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_JSON_TYPE, APIError {
        code: "InvalidJsonType".to_string(),
        description: "The JsonType is invalid. Only DOCUMENT and LINES are supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_QUOTE_FIELDS, APIError {
        code: "InvalidQuoteFields".to_string(),
        description: "The QuoteFields is invalid. Only ALWAYS and ASNEEDED are supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_REQUEST_PARAMETER, APIError {
        code: "InvalidRequestParameter".to_string(),
        description: "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DATA_TYPE, APIError {
        code: "InvalidDataType".to_string(),
        description: "The SQL expression contains an invalid data type.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TEXT_ENCODING, APIError {
        code: "InvalidTextEncoding".to_string(),
        description: "Invalid encoding type. Only UTF-8 encoding is supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TABLE_ALIAS, APIError {
        code: "InvalidTableAlias".to_string(),
        description: "The SQL expression contains an invalid table alias.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_REQUIRED_PARAMETER, APIError {
        code: "MissingRequiredParameter".to_string(),
        description: "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_SERIALIZATION_CONFLICT, APIError {
        code: "ObjectSerializationConflict".to_string(),
        description: "The SelectRequest entity can only contain one of CSV or JSON. Check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SQL_OPERATION, APIError {
        code: "UnsupportedSqlOperation".to_string(),
        description: "Encountered an unsupported SQL operation.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SQL_STRUCTURE, APIError {
        code: "UnsupportedSqlStructure".to_string(),
        description: "Encountered an unsupported SQL structure. Check the SQL Reference.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SYNTAX, APIError {
        code: "UnsupportedSyntax".to_string(),
        description: "Encountered invalid syntax.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_RANGE_HEADER, APIError {
        code: "UnsupportedRangeHeader".to_string(),
        description: "Range header is not supported for this operation.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_CHAR, APIError {
        code: "LexerInvalidChar".to_string(),
        description: "The SQL expression contains an invalid character.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_OPERATOR, APIError {
        code: "LexerInvalidOperator".to_string(),
        description: "The SQL expression contains an invalid literal.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_LITERAL, APIError {
        code: "LexerInvalidLiteral".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_ION_LITERAL, APIError {
        code: "LexerInvalidIONLiteral".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_DATE_PART, APIError {
        code: "ParseExpectedDatePart".to_string(),
        description: "Did not find the expected date part in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_KEYWORD, APIError {
        code: "ParseExpectedKeyword".to_string(),
        description: "Did not find the expected keyword in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_TOKEN_TYPE, APIError {
        code: "ParseExpectedTokenType".to_string(),
        description: "Did not find the expected token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED2_TOKEN_TYPES, APIError {
        code: "ParseExpected2TokenTypes".to_string(),
        description: "Did not find the expected token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_NUMBER, APIError {
        code: "ParseExpectedNumber".to_string(),
        description: "Did not find the expected number in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_RIGHT_PAREN_BUILTIN_FUNCTION_CALL, APIError {
        code: "ParseExpectedRightParenBuiltinFunctionCall".to_string(),
        description: "Did not find the expected right parenthesis character in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_TYPE_NAME, APIError {
        code: "ParseExpectedTypeName".to_string(),
        description: "Did not find the expected type name in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_WHEN_CLAUSE, APIError {
        code: "ParseExpectedWhenClause".to_string(),
        description: "Did not find the expected WHEN clause in the SQL expression. CASE is not supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_TOKEN, APIError {
        code: "ParseUnsupportedToken".to_string(),
        description: "The SQL expression contains an unsupported token.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_LITERALS_GROUP_BY, APIError {
        code: "ParseUnsupportedLiteralsGroupBy".to_string(),
        description: "The SQL expression contains an unsupported use of GROUP BY.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_MEMBER, APIError {
        code: "ParseExpectedMember".to_string(),
        description: "The SQL expression contains an unsupported use of MEMBER.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_SELECT, APIError {
        code: "ParseUnsupportedSelect".to_string(),
        description: "The SQL expression contains an unsupported use of SELECT.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CASE, APIError {
        code: "ParseUnsupportedCase".to_string(),
        description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CASE_CLAUSE, APIError {
        code: "ParseUnsupportedCaseClause".to_string(),
        description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_ALIAS, APIError {
        code: "ParseUnsupportedAlias".to_string(),
        description: "The SQL expression contains an unsupported use of ALIAS.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_SYNTAX, APIError {
        code: "ParseUnsupportedSyntax".to_string(),
        description: "The SQL expression contains unsupported syntax.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNKNOWN_OPERATOR, APIError {
        code: "ParseUnknownOperator".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_MISSING_IDENT_AFTER_AT, APIError {
        code: "ParseMissingIdentAfterAt".to_string(),
        description: "Did not find the expected identifier after the @ symbol in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_OPERATOR, APIError {
        code: "ParseUnexpectedOperator".to_string(),
        description: "The SQL expression contains an unexpected operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_TERM, APIError {
        code: "ParseUnexpectedTerm".to_string(),
        description: "The SQL expression contains an unexpected term.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_TOKEN, APIError {
        code: "ParseUnexpectedToken".to_string(),
        description: "The SQL expression contains an unexpected token.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_KEYWORD, APIError {
        code: "ParseUnexpectedKeyword".to_string(),
        description: "The SQL expression contains an unexpected keyword.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_EXPRESSION, APIError {
        code: "ParseExpectedExpression".to_string(),
        description: "Did not find the expected SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_AFTER_CAST, APIError {
        code: "ParseExpectedLeftParenAfterCast".to_string(),
        description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_VALUE_CONSTRUCTOR, APIError {
        code: "ParseExpectedLeftParenValueConstructor".to_string(),
        description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_BUILTIN_FUNCTION_CALL, APIError {
        code: "ParseExpectedLeftParenBuiltinFunctionCall".to_string(),
        description: "Did not find the expected left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_ARGUMENT_DELIMITER, APIError {
        code: "ParseExpectedArgumentDelimiter".to_string(),
        description: "Did not find the expected argument delimiter in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_CAST_ARITY, APIError {
        code: "ParseCastArity".to_string(),
        description: "The SQL expression CAST has incorrect arity.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_INVALID_TYPE_PARAM, APIError {
        code: "ParseInvalidTypeParam".to_string(),
        description: "The SQL expression contains an invalid parameter value.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EMPTY_SELECT, APIError {
        code: "ParseEmptySelect".to_string(),
        description: "The SQL expression contains an empty SELECT.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_SELECT_MISSING_FROM, APIError {
        code: "ParseSelectMissingFrom".to_string(),
        description: "GROUP is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_GROUP_NAME, APIError {
        code: "ParseExpectedIdentForGroupName".to_string(),
        description: "GROUP is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_ALIAS, APIError {
        code: "ParseExpectedIdentForAlias".to_string(),
        description: "Did not find the expected identifier for the alias in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CALL_WITH_STAR, APIError {
        code: "ParseUnsupportedCallWithStar".to_string(),
        description: "Only COUNT with (*) as a parameter is supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_NON_UNARY_AGGREGATE_FUNCTION_CALL, APIError {
        code: "ParseNonUnaryAggregateFunctionCall".to_string(),
        description: "Only one argument is supported for aggregate functions in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_MALFORMED_JOIN, APIError {
        code: "ParseMalformedJoin".to_string(),
        description: "JOIN is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_AT, APIError {
        code: "ParseExpectedIdentForAt".to_string(),
        description: "Did not find the expected identifier for AT name in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_ASTERISK_IS_NOT_ALONE_IN_SELECT_LIST, APIError {
        code: "ParseAsteriskIsNotAloneInSelectList".to_string(),
        description: "Other expressions are not allowed in the SELECT list when '*' is used without dot notation in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_CANNOT_MIX_SQB_AND_WILDCARD_IN_SELECT_LIST, APIError {
        code: "ParseCannotMixSqbAndWildcardInSelectList".to_string(),
        description: "Cannot mix [] and * in the same expression in a SELECT list in SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_INVALID_CONTEXT_FOR_WILDCARD_IN_SELECT_LIST, APIError {
        code: "ParseInvalidContextForWildcardInSelectList".to_string(),
        description: "Invalid use of * in SELECT list in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INCORRECT_SQL_FUNCTION_ARGUMENT_TYPE, APIError {
        code: "IncorrectSqlFunctionArgumentType".to_string(),
        description: "Incorrect type of arguments in function call in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_VALUE_PARSE_FAILURE, APIError {
        code: "ValueParseFailure".to_string(),
        description: "Time stamp parse failure in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_ARGUMENTS, APIError {
        code: "EvaluatorInvalidArguments".to_string(),
        description: "Incorrect number of arguments in the function call in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INTEGER_OVERFLOW, APIError {
        code: "IntegerOverflow".to_string(),
        description: "Int overflow or underflow in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LIKE_INVALID_INPUTS, APIError {
        code: "LikeInvalidInputs".to_string(),
        description: "Invalid argument given to the LIKE clause in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_CAST_FAILED, APIError {
        code: "CastFailed".to_string(),
        description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_CAST, APIError {
        code: "InvalidCast".to_string(),
        description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN, APIError {
        code: "EvaluatorInvalidTimestampFormatPattern".to_string(),
        description: "Time stamp format pattern requires additional fields in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL_FOR_PARSING, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternSymbolForParsing".to_string(),
        description: "Time stamp format pattern contains a valid format symbol that cannot be applied to time stamp parsing in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_DUPLICATE_FIELDS, APIError {
        code: "EvaluatorTimestampFormatPatternDuplicateFields".to_string(),
        description: "Time stamp format pattern contains multiple format specifiers representing the time stamp field in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_HOUR_CLOCK_AM_PM_MISMATCH, APIError {
        code: "EvaluatorUnterminatedTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains unterminated token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_UNTERMINATED_TIMESTAMP_FORMAT_PATTERN_TOKEN, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_TOKEN, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternSymbol".to_string(),
        description: "Time stamp format pattern contains an invalid symbol in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_BINDING_DOES_NOT_EXIST, APIError {
        code: "ErrEvaluatorBindingDoesNotExist".to_string(),
        description: "A column name or a path provided does not exist in the SQL expression".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_HEADERS, APIError {
        code: "MissingHeaders".to_string(),
        description: "Some headers in the query are missing from the file. Check the file and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COLUMN_INDEX, APIError {
        code: "InvalidColumnIndex".to_string(),
        description: "The column index is invalid. Please check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DECOMPRESSED_SIZE, APIError {
        code: "XMinioInvalidDecompressedSize".to_string(),
        description: "The data provided is unfit for decompression".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADD_USER_INVALID_ARGUMENT, APIError {
        code: "XMinioInvalidIAMCredentials".to_string(),
        description: "Credential is not allowed to be same as admin access key".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT, APIError {
        code: "XMinioInvalidResource".to_string(),
        description: "Policy, user or group names are not allowed to begin or end with space characters".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_ACCOUNT_NOT_ELIGIBLE, APIError {
        code: "XMinioInvalidIAMCredentials".to_string(),
        description: "The administrator key is not eligible for this operation".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ACCOUNT_NOT_ELIGIBLE, APIError {
        code: "XMinioInvalidIAMCredentials".to_string(),
        description: "The account key is not eligible for this operation".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND, APIError {
        code: "XMinioInvalidIAMCredentials".to_string(),
        description: "The specified service account is not found".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_POST_POLICY_CONDITION_INVALID_FORMAT, APIError {
        code: "PostPolicyInvalidKeyName".to_string(),
        description: "Invalid according to Policy: Policy Condition failed".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_CHECKSUM, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid checksum provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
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
        code: "XMinioPolicyAlreadyAttached".to_string(),
        description: "The specified policy is already attached.".to_string(),
        http_status_code: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    errors.insert(ERR_POLICY_NOT_ATTACHED, APIError {
        code: "XMinioPolicyNotAttached".to_string(),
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
        code: "XMinioLDAPNotEnabled".to_string(),
        description: "LDAP is not enabled. LDAP must be enabled to make LDAP requests.".to_string(),
        http_status_code: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME, APIError {
        code: "XMinioLDAPExpectedLoginName".to_string(),
        description: "Expected LDAP short username but was given full DN.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_INVALID_GROUP_NAME, APIError {
        code: "XMinioInvalidGroupName".to_string(),
        description: "The group name is invalid.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADD_USER_VALID_UTF, APIError {
        code: "XMinioInvalidUTF".to_string(),
        description: "Invalid UTF-8 character detected.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    ErrorCodeMap(errors)
});

// Code generated by "stringer -type=APIErrorCode -trimprefix=Err api-errors.go"; DO NOT EDIT.

// An "invalid array index" compiler error signifies that the constant values have changed.
// Re-run the stringer command to generate them again.
const _API_ERROR_CODE_ORDER: [APIErrorCode; 335] = [
    ERR_NONE, ERR_ACCESS_DENIED, ERR_BAD_DIGEST, ERR_ENTITY_TOO_SMALL, ERR_ENTITY_TOO_LARGE, ERR_POLICY_TOO_LARGE,
    ERR_INCOMPLETE_BODY, ERR_INTERNAL_ERROR, ERR_INVALID_ACCESS_KEY_ID, ERR_ACCESS_KEY_DISABLED, ERR_INVALID_ARGUMENT,
    ERR_INVALID_BUCKET_NAME, ERR_INVALID_DIGEST, ERR_INVALID_RANGE, ERR_INVALID_RANGE_PART_NUMBER, ERR_INVALID_COPY_PART_RANGE,
    ERR_INVALID_COPY_PART_RANGE_SOURCE, ERR_INVALID_MAX_KEYS, ERR_INVALID_ENCODING_METHOD, ERR_INVALID_MAX_UPLOADS,
    ERR_INVALID_MAX_PARTS, ERR_INVALID_PART_NUMBER_MARKER, ERR_INVALID_PART_NUMBER, ERR_INVALID_REQUEST_BODY, ERR_INVALID_COPY_SOURCE,
    ERR_INVALID_METADATA_DIRECTIVE, ERR_INVALID_COPY_DEST, ERR_INVALID_POLICY_DOCUMENT, ERR_INVALID_OBJECT_STATE, ERR_MALFORMED_XML,
    ERR_MISSING_CONTENT_LENGTH, ERR_MISSING_CONTENT_MD5, ERR_MISSING_REQUEST_BODY_ERROR, ERR_MISSING_SECURITY_HEADER,
    ERR_NO_SUCH_BUCKET, ERR_NO_SUCH_BUCKET_POLICY, ERR_NO_SUCH_BUCKET_LIFECYCLE, ERR_NO_SUCH_LIFECYCLE_CONFIGURATION,
    ERR_INVALID_LIFECYCLE_WITH_OBJECT_LOCK, ERR_NO_SUCH_BUCKET_SSE_CONFIG, ERR_NO_SUCH_CORS_CONFIGURATION,
    ERR_NO_SUCH_WEBSITE_CONFIGURATION, ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR,
    ERR_REPLICATION_DESTINATION_MISSING_LOCK, ERR_REMOTE_TARGET_NOT_FOUND_ERROR, ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
    ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR, ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE, ERR_BUCKET_REMOTE_ALREADY_EXISTS,
    ERR_BUCKET_REMOTE_LABEL_IN_USE, ERR_BUCKET_REMOTE_ARN_TYPE_INVALID, ERR_BUCKET_REMOTE_ARN_INVALID,
    ERR_BUCKET_REMOTE_REMOVE_DISALLOWED, ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR,
    ERR_REPLICATION_NEEDS_VERSIONING_ERROR, ERR_REPLICATION_BUCKET_NEEDS_VERSIONING_ERROR, ERR_REPLICATION_DENY_EDIT_ERROR,
    ERR_REMOTE_TARGET_DENY_ADD_ERROR, ERR_REPLICATION_NO_EXISTING_OBJECTS, ERR_REPLICATION_VALIDATION_ERROR,
    ERR_REPLICATION_PERMISSION_CHECK_ERROR, ERR_OBJECT_RESTORE_ALREADY_IN_PROGRESS, ERR_NO_SUCH_KEY, ERR_NO_SUCH_UPLOAD,
    ERR_INVALID_VERSION_ID, ERR_NO_SUCH_VERSION, ERR_NOT_IMPLEMENTED, ERR_PRECONDITION_FAILED, ERR_REQUEST_TIME_TOO_SKEWED,
    ERR_SIGNATURE_DOES_NOT_MATCH, ERR_METHOD_NOT_ALLOWED, ERR_INVALID_PART, ERR_INVALID_PART_ORDER, ERR_MISSING_PART,
    ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_MALFORMED_POST_REQUEST, ERR_POST_FILE_REQUIRED, ERR_SIGNATURE_VERSION_NOT_SUPPORTED,
    ERR_BUCKET_NOT_EMPTY, ERR_ALL_ACCESS_DISABLED, ERR_POLICY_INVALID_VERSION, ERR_MISSING_FIELDS, ERR_MISSING_CRED_TAG,
    ERR_CRED_MALFORMED, ERR_INVALID_REGION, ERR_INVALID_SERVICE_S3, ERR_INVALID_SERVICE_STS, ERR_INVALID_REQUEST_VERSION,
    ERR_MISSING_SIGN_TAG, ERR_MISSING_SIGN_HEADERS_TAG, ERR_MALFORMED_DATE, ERR_MALFORMED_PRESIGNED_DATE,
    ERR_MALFORMED_CREDENTIAL_DATE, ERR_MALFORMED_EXPIRES, ERR_NEGATIVE_EXPIRES, ERR_AUTH_HEADER_EMPTY, ERR_EXPIRED_PRESIGN_REQUEST,
    ERR_REQUEST_NOT_READY_YET, ERR_UNSIGNED_HEADERS, ERR_MISSING_DATE_HEADER, ERR_INVALID_QUERY_SIGNATURE_ALGO,
    ERR_INVALID_QUERY_PARAMS, ERR_BUCKET_ALREADY_OWNED_BY_YOU, ERR_INVALID_DURATION, ERR_BUCKET_ALREADY_EXISTS,
    ERR_METADATA_TOO_LARGE, ERR_UNSUPPORTED_METADATA, ERR_UNSUPPORTED_HOST_HEADER, ERR_MAXIMUM_EXPIRES, ERR_SLOW_DOWN_READ,
    ERR_SLOW_DOWN_WRITE, ERR_MAX_VERSIONS_EXCEEDED, ERR_INVALID_PREFIX_MARKER, ERR_BAD_REQUEST, ERR_KEY_TOO_LONG_ERROR,
    ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND, ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED,
    ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION, ERR_OBJECT_LOCKED, ERR_INVALID_RETENTION_DATE, ERR_PAST_OBJECT_LOCK_RETAIN_DATE,
    ERR_UNKNOWN_WORM_MODE_DIRECTIVE, ERR_BUCKET_TAGGING_NOT_FOUND, ERR_OBJECT_LOCK_INVALID_HEADERS, ERR_INVALID_TAG_DIRECTIVE,
    ERR_POLICY_ALREADY_ATTACHED, ERR_POLICY_NOT_ATTACHED, ERR_EXCESS_DATA, ERR_POLICY_INVALID_NAME, ERR_NO_TOKEN_REVOKE_TYPE,
    ERR_ADMIN_OPEN_ID_NOT_ENABLED, ERR_ADMIN_NO_SUCH_ACCESS_KEY, ERR_INVALID_ENCRYPTION_METHOD, ERR_INVALID_ENCRYPTION_KEY_ID,
    ERR_INSECURE_SSE_CUSTOMER_REQUEST, ERR_SSE_MULTIPART_ENCRYPTED, ERR_SSE_ENCRYPTED_OBJECT, ERR_INVALID_ENCRYPTION_PARAMETERS,
    ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC, ERR_INVALID_SSE_CUSTOMER_ALGORITHM, ERR_INVALID_SSE_CUSTOMER_KEY,
    ERR_MISSING_SSE_CUSTOMER_KEY, ERR_MISSING_SSE_CUSTOMER_KEY_MD5, ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH,
    ERR_INVALID_SSE_CUSTOMER_PARAMETERS, ERR_INCOMPATIBLE_ENCRYPTION_METHOD, ERR_KMS_NOT_CONFIGURED, ERR_KMS_KEY_NOT_FOUND_EXCEPTION,
    ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED, ERR_NO_ACCESS_KEY, ERR_INVALID_TOKEN, ERR_EVENT_NOTIFICATION, ERR_ARN_NOTIFICATION,
    ERR_REGION_NOTIFICATION, ERR_OVERLAPPING_FILTER_NOTIFICATION, ERR_FILTER_NAME_INVALID, ERR_FILTER_NAME_PREFIX,
    ERR_FILTER_NAME_SUFFIX, ERR_FILTER_VALUE_INVALID, ERR_OVERLAPPING_CONFIGS, ERR_UNSUPPORTED_NOTIFICATION,
    ERR_CONTENT_SHA256_MISMATCH, ERR_CONTENT_CHECKSUM_MISMATCH, ERR_STORAGE_FULL, ERR_REQUEST_BODY_PARSE,
    ERR_OBJECT_EXISTS_AS_DIRECTORY, ERR_INVALID_OBJECT_NAME, ERR_INVALID_OBJECT_NAME_PREFIX_SLASH, ERR_INVALID_RESOURCE_NAME,
    ERR_INVALID_LIFECYCLE_QUERY_PARAMETER, ERR_SERVER_NOT_INITIALIZED, ERR_BUCKET_METADATA_NOT_INITIALIZED, ERR_REQUEST_TIMEDOUT,
    ERR_CLIENT_DISCONNECTED, ERR_TOO_MANY_REQUESTS, ERR_INVALID_REQUEST, ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR,
    ERR_INVALID_STORAGE_CLASS, ERR_BACKEND_DOWN, ERR_MALFORMED_JSON, ERR_ADMIN_NO_SUCH_USER, ERR_ADMIN_NO_SUCH_USER_LDAP_WARN,
    ERR_ADMIN_LDAP_EXPECTED_LOGIN_NAME, ERR_ADMIN_NO_SUCH_GROUP, ERR_ADMIN_GROUP_NOT_EMPTY, ERR_ADMIN_GROUP_DISABLED,
    ERR_ADMIN_INVALID_GROUP_NAME, ERR_ADMIN_NO_SUCH_JOB, ERR_ADMIN_NO_SUCH_POLICY, ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED,
    ERR_ADMIN_INVALID_ARGUMENT, ERR_ADMIN_INVALID_ACCESS_KEY, ERR_ADMIN_INVALID_SECRET_KEY, ERR_ADMIN_CONFIG_NO_QUORUM,
    ERR_ADMIN_CONFIG_TOO_LARGE, ERR_ADMIN_CONFIG_BAD_JSON, ERR_ADMIN_NO_SUCH_CONFIG_TARGET, ERR_ADMIN_CONFIG_ENV_OVERRIDDEN,
    ERR_ADMIN_CONFIG_DUPLICATE_KEYS, ERR_ADMIN_CONFIG_INVALID_IDP_TYPE, ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME,
    ERR_ADMIN_CONFIG_LDAP_VALIDATION, ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS, ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST,
    ERR_INSECURE_CLIENT_REQUEST, ERR_OBJECT_TAMPERED, ERR_ADMIN_LDAP_NOT_ENABLED, ERR_SITE_REPLICATION_INVALID_REQUEST,
    ERR_SITE_REPLICATION_PEER_RESP, ERR_SITE_REPLICATION_BACKEND_ISSUE, ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR,
    ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR, ERR_SITE_REPLICATION_BUCKET_META_ERROR, ERR_SITE_REPLICATION_IAM_ERROR,
    ERR_SITE_REPLICATION_CONFIG_MISSING, ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH, ERR_ADMIN_REBALANCE_ALREADY_STARTED,
    ERR_ADMIN_REBALANCE_NOT_STARTED, ERR_ADMIN_BUCKET_QUOTA_EXCEEDED, ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION, ERR_HEAL_NOT_IMPLEMENTED,
    ERR_HEAL_NO_SUCH_PROCESS, ERR_HEAL_INVALID_CLIENT_TOKEN, ERR_HEAL_MISSING_BUCKET, ERR_HEAL_ALREADY_RUNNING,
    ERR_HEAL_OVERLAPPING_PATHS, ERR_INCORRECT_CONTINUATION_TOKEN, ERR_EMPTY_REQUEST_BODY, ERR_UNSUPPORTED_FUNCTION,
    ERR_INVALID_EXPRESSION_TYPE, ERR_BUSY, ERR_UNAUTHORIZED_ACCESS, ERR_EXPRESSION_TOO_LONG, ERR_ILLEGAL_SQL_FUNCTION_ARGUMENT,
    ERR_INVALID_KEY_PATH, ERR_INVALID_COMPRESSION_FORMAT, ERR_INVALID_FILE_HEADER_INFO, ERR_INVALID_JSON_TYPE,
    ERR_INVALID_QUOTE_FIELDS, ERR_INVALID_REQUEST_PARAMETER, ERR_INVALID_DATA_TYPE, ERR_INVALID_TEXT_ENCODING,
    ERR_INVALID_DATA_SOURCE, ERR_INVALID_TABLE_ALIAS, ERR_MISSING_REQUIRED_PARAMETER, ERR_OBJECT_SERIALIZATION_CONFLICT,
    ERR_UNSUPPORTED_SQL_OPERATION, ERR_UNSUPPORTED_SQL_STRUCTURE, ERR_UNSUPPORTED_SYNTAX, ERR_UNSUPPORTED_RANGE_HEADER,
    ERR_LEXER_INVALID_CHAR, ERR_LEXER_INVALID_OPERATOR, ERR_LEXER_INVALID_LITERAL, ERR_LEXER_INVALID_ION_LITERAL,
    ERR_PARSE_EXPECTED_DATE_PART, ERR_PARSE_EXPECTED_KEYWORD, ERR_PARSE_EXPECTED_TOKEN_TYPE, ERR_PARSE_EXPECTED2_TOKEN_TYPES,
    ERR_PARSE_EXPECTED_NUMBER, ERR_PARSE_EXPECTED_RIGHT_PAREN_BUILTIN_FUNCTION_CALL, ERR_PARSE_EXPECTED_TYPE_NAME,
    ERR_PARSE_EXPECTED_WHEN_CLAUSE, ERR_PARSE_UNSUPPORTED_TOKEN, ERR_PARSE_UNSUPPORTED_LITERALS_GROUP_BY, ERR_PARSE_EXPECTED_MEMBER,
    ERR_PARSE_UNSUPPORTED_SELECT, ERR_PARSE_UNSUPPORTED_CASE, ERR_PARSE_UNSUPPORTED_CASE_CLAUSE, ERR_PARSE_UNSUPPORTED_ALIAS,
    ERR_PARSE_UNSUPPORTED_SYNTAX, ERR_PARSE_UNKNOWN_OPERATOR, ERR_PARSE_MISSING_IDENT_AFTER_AT, ERR_PARSE_UNEXPECTED_OPERATOR,
    ERR_PARSE_UNEXPECTED_TERM, ERR_PARSE_UNEXPECTED_TOKEN, ERR_PARSE_UNEXPECTED_KEYWORD, ERR_PARSE_EXPECTED_EXPRESSION,
    ERR_PARSE_EXPECTED_LEFT_PAREN_AFTER_CAST, ERR_PARSE_EXPECTED_LEFT_PAREN_VALUE_CONSTRUCTOR,
    ERR_PARSE_EXPECTED_LEFT_PAREN_BUILTIN_FUNCTION_CALL, ERR_PARSE_EXPECTED_ARGUMENT_DELIMITER, ERR_PARSE_CAST_ARITY,
    ERR_PARSE_INVALID_TYPE_PARAM, ERR_PARSE_EMPTY_SELECT, ERR_PARSE_SELECT_MISSING_FROM, ERR_PARSE_EXPECTED_IDENT_FOR_GROUP_NAME,
    ERR_PARSE_EXPECTED_IDENT_FOR_ALIAS, ERR_PARSE_UNSUPPORTED_CALL_WITH_STAR, ERR_PARSE_NON_UNARY_AGGREGATE_FUNCTION_CALL,
    ERR_PARSE_MALFORMED_JOIN, ERR_PARSE_EXPECTED_IDENT_FOR_AT, ERR_PARSE_ASTERISK_IS_NOT_ALONE_IN_SELECT_LIST,
    ERR_PARSE_CANNOT_MIX_SQB_AND_WILDCARD_IN_SELECT_LIST, ERR_PARSE_INVALID_CONTEXT_FOR_WILDCARD_IN_SELECT_LIST,
    ERR_INCORRECT_SQL_FUNCTION_ARGUMENT_TYPE, ERR_VALUE_PARSE_FAILURE, ERR_EVALUATOR_INVALID_ARGUMENTS, ERR_INTEGER_OVERFLOW,
    ERR_LIKE_INVALID_INPUTS, ERR_CAST_FAILED, ERR_INVALID_CAST, ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN,
    ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL_FOR_PARSING, ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_DUPLICATE_FIELDS,
    ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_HOUR_CLOCK_AM_PM_MISMATCH, ERR_EVALUATOR_UNTERMINATED_TIMESTAMP_FORMAT_PATTERN_TOKEN,
    ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_TOKEN, ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL,
    ERR_EVALUATOR_BINDING_DOES_NOT_EXIST, ERR_MISSING_HEADERS, ERR_INVALID_COLUMN_INDEX,
    ERR_ADMIN_CONFIG_NOTIFICATION_TARGETS_FAILED, ERR_ADMIN_PROFILER_NOT_ENABLED, ERR_INVALID_DECOMPRESSED_SIZE,
    ERR_ADD_USER_INVALID_ARGUMENT, ERR_ADD_USER_VALID_UTF, ERR_ADMIN_RESOURCE_INVALID_ARGUMENT, ERR_ADMIN_ACCOUNT_NOT_ELIGIBLE,
    ERR_ACCOUNT_NOT_ELIGIBLE, ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND, ERR_POST_POLICY_CONDITION_INVALID_FORMAT, ERR_INVALID_CHECKSUM,
    ERR_LAMBDA_ARN_INVALID, ERR_LAMBDA_ARN_NOT_FOUND, ERR_INVALID_ATTRIBUTE_NAME, ERR_ADMIN_NO_ACCESS_KEY, ERR_ADMIN_NO_SECRET_KEY,
    ERR_IAM_NOT_INITIALIZED, ERR_MULTIPART_LISTING_LEGACY, ERR_MULTIPART_LISTING_IDENTITY, ERR_SLOW_DOWN, API_ERR_CODE_END,
];

const _: () = {
    let mut i = 0;
    while i < _API_ERROR_CODE_ORDER.len() {
        assert!(_API_ERROR_CODE_ORDER[i].0 as i64 == i as i64);
        i += 1;
    }
};

const _API_ERROR_CODE_NAME: &str = "NoneAccessDeniedBadDigestEntityTooSmallEntityTooLargePolicyTooLargeIncompleteBodyInternalErrorInvalidAccessKeyIDAccessKeyDisabledInvalidArgumentInvalidBucketNameInvalidDigestInvalidRangeInvalidRangePartNumberInvalidCopyPartRangeInvalidCopyPartRangeSourceInvalidMaxKeysInvalidEncodingMethodInvalidMaxUploadsInvalidMaxPartsInvalidPartNumberMarkerInvalidPartNumberInvalidRequestBodyInvalidCopySourceInvalidMetadataDirectiveInvalidCopyDestInvalidPolicyDocumentInvalidObjectStateMalformedXMLMissingContentLengthMissingContentMD5MissingRequestBodyErrorMissingSecurityHeaderNoSuchBucketNoSuchBucketPolicyNoSuchBucketLifecycleNoSuchLifecycleConfigurationInvalidLifecycleWithObjectLockNoSuchBucketSSEConfigNoSuchCORSConfigurationNoSuchWebsiteConfigurationReplicationConfigurationNotFoundErrorRemoteDestinationNotFoundErrorReplicationDestinationMissingLockRemoteTargetNotFoundErrorReplicationRemoteConnectionErrorReplicationBandwidthLimitErrorBucketRemoteIdenticalToSourceBucketRemoteAlreadyExistsBucketRemoteLabelInUseBucketRemoteArnTypeInvalidBucketRemoteArnInvalidBucketRemoteRemoveDisallowedRemoteTargetNotVersionedErrorReplicationSourceNotVersionedErrorReplicationNeedsVersioningErrorReplicationBucketNeedsVersioningErrorReplicationDenyEditErrorRemoteTargetDenyAddErrorReplicationNoExistingObjectsReplicationValidationErrorReplicationPermissionCheckErrorObjectRestoreAlreadyInProgressNoSuchKeyNoSuchUploadInvalidVersionIDNoSuchVersionNotImplementedPreconditionFailedRequestTimeTooSkewedSignatureDoesNotMatchMethodNotAllowedInvalidPartInvalidPartOrderMissingPartAuthorizationHeaderMalformedMalformedPOSTRequestPOSTFileRequiredSignatureVersionNotSupportedBucketNotEmptyAllAccessDisabledPolicyInvalidVersionMissingFieldsMissingCredTagCredMalformedInvalidRegionInvalidServiceS3InvalidServiceSTSInvalidRequestVersionMissingSignTagMissingSignHeadersTagMalformedDateMalformedPresignedDateMalformedCredentialDateMalformedExpiresNegativeExpiresAuthHeaderEmptyExpiredPresignRequestRequestNotReadyYetUnsignedHeadersMissingDateHeaderInvalidQuerySignatureAlgoInvalidQueryParamsBucketAlreadyOwnedByYouInvalidDurationBucketAlreadyExistsMetadataTooLargeUnsupportedMetadataUnsupportedHostHeaderMaximumExpiresSlowDownReadSlowDownWriteMaxVersionsExceededInvalidPrefixMarkerBadRequestKeyTooLongErrorInvalidBucketObjectLockConfigurationObjectLockConfigurationNotFoundObjectLockConfigurationNotAllowedNoSuchObjectLockConfigurationObjectLockedInvalidRetentionDatePastObjectLockRetainDateUnknownWORMModeDirectiveBucketTaggingNotFoundObjectLockInvalidHeadersInvalidTagDirectivePolicyAlreadyAttachedPolicyNotAttachedExcessDataPolicyInvalidNameNoTokenRevokeTypeAdminOpenIDNotEnabledAdminNoSuchAccessKeyInvalidEncryptionMethodInvalidEncryptionKeyIDInsecureSSECustomerRequestSSEMultipartEncryptedSSEEncryptedObjectInvalidEncryptionParametersInvalidEncryptionParametersSSECInvalidSSECustomerAlgorithmInvalidSSECustomerKeyMissingSSECustomerKeyMissingSSECustomerKeyMD5SSECustomerKeyMD5MismatchInvalidSSECustomerParametersIncompatibleEncryptionMethodKMSNotConfiguredKMSKeyNotFoundExceptionKMSDefaultKeyAlreadyConfiguredNoAccessKeyInvalidTokenEventNotificationARNNotificationRegionNotificationOverlappingFilterNotificationFilterNameInvalidFilterNamePrefixFilterNameSuffixFilterValueInvalidOverlappingConfigsUnsupportedNotificationContentSHA256MismatchContentChecksumMismatchStorageFullRequestBodyParseObjectExistsAsDirectoryInvalidObjectNameInvalidObjectNamePrefixSlashInvalidResourceNameInvalidLifecycleQueryParameterServerNotInitializedBucketMetadataNotInitializedRequestTimedoutClientDisconnectedTooManyRequestsInvalidRequestTransitionStorageClassNotFoundErrorInvalidStorageClassBackendDownMalformedJSONAdminNoSuchUserAdminNoSuchUserLDAPWarnAdminLDAPExpectedLoginNameAdminNoSuchGroupAdminGroupNotEmptyAdminGroupDisabledAdminInvalidGroupNameAdminNoSuchJobAdminNoSuchPolicyAdminPolicyChangeAlreadyAppliedAdminInvalidArgumentAdminInvalidAccessKeyAdminInvalidSecretKeyAdminConfigNoQuorumAdminConfigTooLargeAdminConfigBadJSONAdminNoSuchConfigTargetAdminConfigEnvOverriddenAdminConfigDuplicateKeysAdminConfigInvalidIDPTypeAdminConfigLDAPNonDefaultConfigNameAdminConfigLDAPValidationAdminConfigIDPCfgNameAlreadyExistsAdminConfigIDPCfgNameDoesNotExistInsecureClientRequestObjectTamperedAdminLDAPNotEnabledSiteReplicationInvalidRequestSiteReplicationPeerRespSiteReplicationBackendIssueSiteReplicationServiceAccountErrorSiteReplicationBucketConfigErrorSiteReplicationBucketMetaErrorSiteReplicationIAMErrorSiteReplicationConfigMissingSiteReplicationIAMConfigMismatchAdminRebalanceAlreadyStartedAdminRebalanceNotStartedAdminBucketQuotaExceededAdminNoSuchQuotaConfigurationHealNotImplementedHealNoSuchProcessHealInvalidClientTokenHealMissingBucketHealAlreadyRunningHealOverlappingPathsIncorrectContinuationTokenEmptyRequestBodyUnsupportedFunctionInvalidExpressionTypeBusyUnauthorizedAccessExpressionTooLongIllegalSQLFunctionArgumentInvalidKeyPathInvalidCompressionFormatInvalidFileHeaderInfoInvalidJSONTypeInvalidQuoteFieldsInvalidRequestParameterInvalidDataTypeInvalidTextEncodingInvalidDataSourceInvalidTableAliasMissingRequiredParameterObjectSerializationConflictUnsupportedSQLOperationUnsupportedSQLStructureUnsupportedSyntaxUnsupportedRangeHeaderLexerInvalidCharLexerInvalidOperatorLexerInvalidLiteralLexerInvalidIONLiteralParseExpectedDatePartParseExpectedKeywordParseExpectedTokenTypeParseExpected2TokenTypesParseExpectedNumberParseExpectedRightParenBuiltinFunctionCallParseExpectedTypeNameParseExpectedWhenClauseParseUnsupportedTokenParseUnsupportedLiteralsGroupByParseExpectedMemberParseUnsupportedSelectParseUnsupportedCaseParseUnsupportedCaseClauseParseUnsupportedAliasParseUnsupportedSyntaxParseUnknownOperatorParseMissingIdentAfterAtParseUnexpectedOperatorParseUnexpectedTermParseUnexpectedTokenParseUnexpectedKeywordParseExpectedExpressionParseExpectedLeftParenAfterCastParseExpectedLeftParenValueConstructorParseExpectedLeftParenBuiltinFunctionCallParseExpectedArgumentDelimiterParseCastArityParseInvalidTypeParamParseEmptySelectParseSelectMissingFromParseExpectedIdentForGroupNameParseExpectedIdentForAliasParseUnsupportedCallWithStarParseNonUnaryAggregateFunctionCallParseMalformedJoinParseExpectedIdentForAtParseAsteriskIsNotAloneInSelectListParseCannotMixSqbAndWildcardInSelectListParseInvalidContextForWildcardInSelectListIncorrectSQLFunctionArgumentTypeValueParseFailureEvaluatorInvalidArgumentsIntegerOverflowLikeInvalidInputsCastFailedInvalidCastEvaluatorInvalidTimestampFormatPatternEvaluatorInvalidTimestampFormatPatternSymbolForParsingEvaluatorTimestampFormatPatternDuplicateFieldsEvaluatorTimestampFormatPatternHourClockAmPmMismatchEvaluatorUnterminatedTimestampFormatPatternTokenEvaluatorInvalidTimestampFormatPatternTokenEvaluatorInvalidTimestampFormatPatternSymbolEvaluatorBindingDoesNotExistMissingHeadersInvalidColumnIndexAdminConfigNotificationTargetsFailedAdminProfilerNotEnabledInvalidDecompressedSizeAddUserInvalidArgumentAddUserValidUTFAdminResourceInvalidArgumentAdminAccountNotEligibleAccountNotEligibleAdminServiceAccountNotFoundPostPolicyConditionInvalidFormatInvalidChecksumLambdaARNInvalidLambdaARNNotFoundInvalidAttributeNameAdminNoAccessKeyAdminNoSecretKeyIAMNotInitializedMultipartListingLegacyMultipartListingIdentitySlowDownapiErrCodeEnd";

static _API_ERROR_CODE_INDEX: [u16; 336] = [0, 4, 16, 25, 39, 53, 67, 81, 94, 112, 129, 144, 161, 174, 186, 208, 228, 254, 268, 289, 306, 321, 344, 361, 379, 396, 420, 435, 456, 474, 486, 506, 523, 546, 567, 579, 597, 618, 646, 676, 697, 720, 746, 783, 813, 846, 871, 903, 933, 962, 987, 1009, 1035, 1057, 1085, 1114, 1148, 1179, 1216, 1240, 1264, 1292, 1318, 1349, 1379, 1388, 1400, 1416, 1429, 1443, 1461, 1481, 1502, 1518, 1529, 1545, 1556, 1584, 1604, 1620, 1648, 1662, 1679, 1699, 1712, 1726, 1739, 1752, 1768, 1785, 1806, 1820, 1841, 1854, 1876, 1899, 1915, 1930, 1945, 1966, 1984, 1999, 2016, 2041, 2059, 2082, 2097, 2116, 2132, 2151, 2172, 2186, 2198, 2211, 2230, 2249, 2259, 2274, 2310, 2341, 2374, 2403, 2415, 2435, 2459, 2483, 2504, 2528, 2547, 2568, 2585, 2595, 2612, 2629, 2650, 2670, 2693, 2715, 2741, 2762, 2780, 2807, 2838, 2865, 2886, 2907, 2931, 2956, 2984, 3012, 3028, 3051, 3081, 3092, 3104, 3121, 3136, 3154, 3183, 3200, 3216, 3232, 3250, 3268, 3291, 3312, 3335, 3346, 3362, 3385, 3402, 3430, 3449, 3479, 3499, 3527, 3542, 3560, 3575, 3589, 3624, 3643, 3654, 3667, 3682, 3705, 3731, 3747, 3765, 3783, 3804, 3818, 3835, 3866, 3886, 3907, 3928, 3947, 3966, 3984, 4007, 4031, 4055, 4080, 4115, 4140, 4174, 4207, 4228, 4242, 4261, 4290, 4313, 4340, 4374, 4406, 4436, 4459, 4487, 4519, 4547, 4571, 4595, 4624, 4642, 4659, 4681, 4698, 4716, 4736, 4762, 4778, 4797, 4818, 4822, 4840, 4857, 4883, 4897, 4921, 4942, 4957, 4975, 4998, 5013, 5032, 5049, 5066, 5090, 5117, 5140, 5163, 5180, 5202, 5218, 5238, 5257, 5279, 5300, 5320, 5342, 5366, 5385, 5427, 5448, 5471, 5492, 5523, 5542, 5564, 5584, 5610, 5631, 5653, 5673, 5697, 5720, 5739, 5759, 5781, 5804, 5835, 5873, 5914, 5944, 5958, 5979, 5995, 6017, 6047, 6073, 6101, 6135, 6153, 6176, 6211, 6251, 6293, 6325, 6342, 6367, 6382, 6399, 6409, 6420, 6458, 6512, 6558, 6610, 6658, 6701, 6745, 6773, 6787, 6805, 6841, 6864, 6887, 6909, 6924, 6952, 6975, 6993, 7020, 7052, 7067, 7083, 7100, 7120, 7136, 7152, 7169, 7191, 7215, 7223, 7236];

impl APIErrorCode {
	pub fn string(&self) -> String {
		let i = self.0 as i64;
		let index = (i - 0) as i64;
		if i < 0 || index >= (_API_ERROR_CODE_INDEX.len() as i64) - 1 {
			return "APIErrorCode(".to_string() + &i.to_string() + ")";
		}
		_API_ERROR_CODE_NAME[_API_ERROR_CODE_INDEX[index as usize] as usize.._API_ERROR_CODE_INDEX[index as usize + 1] as usize].to_string()
	}
}

// Integrity failures of an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TamperError {
    /// the object was modified (Go `cmd/encryption-v1.go`; `cmd::encryption_v1` re-exports it, the
    /// ErrObjectTampered description below is its text).
    #[error("The requested object was modified and may be compromised")]
    ObjectTampered,
}
