//! R8 (W3): the S3 API error vocabulary. `APIError`, `APIErrorResponse` (the XML error body), `APIErrorCode` with all
//! `ErrXxx` codes (the numbering is the Go iota order, pinned by the stringer table below) and the `errorCodes` table
//! (code -> `APIError`) were part of `cmd::api_errors` (Go `cmd/api-errors.go`); that stem re-exports this module.
//! `toAPIError` / `toAPIErrorCode` / `getAPIErrorResponse` map storage errors and read the site region, so they stay in
//! `cmd`; the region-dependent `ToAPIErr*` lookups stay there as an extension trait over the pure
//! [`errorCodeMap::ToAPIErrWithRegion`].
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;
use http::StatusCode;
use s3lite_xmlio as xml;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// The numeric HTTP status of an API error.
pub const fn http_status(c: StatusCode) -> i32 {
    c.as_u16() as i32
}

// APIError structure
#[derive(Debug, Clone, Default, PartialEq)]
pub struct APIError {
    pub Code: String,
    pub Description: String,
    pub HTTPStatusCode: i32,
    pub ObjectSize: String,
    pub RangeRequested: String,
}

// APIErrorResponse - error response format
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "Error")]
pub struct APIErrorResponse {
    #[serde(skip)]
    pub XMLName: xml::Name,
    pub Code: String,
    pub Message: String,
    #[serde(rename = "Key", skip_serializing_if = "String::is_empty")]
    pub Key: String,
    #[serde(rename = "BucketName", skip_serializing_if = "String::is_empty")]
    pub BucketName: String,
    pub Resource: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub Region: String,
    #[serde(rename = "RequestId")]
    pub RequestID: String,
    #[serde(rename = "HostId")]
    pub HostID: String,
    #[serde(rename = "ActualObjectSize", skip_serializing_if = "String::is_empty")]
    pub ActualObjectSize: String,
    #[serde(rename = "RangeRequested", skip_serializing_if = "String::is_empty")]
    pub RangeRequested: String,
}

// APIErrorCode type of error status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct APIErrorCode(pub i32);

//go:generate stringer -type=APIErrorCode -trimprefix=Err $GOFILE

// Error codes, non exhaustive list - http://docs.aws.amazon.com/AmazonS3/latest/API/ErrorResponses.html
// (iota numbering preserved from the Go const block)
pub const ErrNone: APIErrorCode = APIErrorCode(0);
pub const ErrAccessDenied: APIErrorCode = APIErrorCode(1);
pub const ErrBadDigest: APIErrorCode = APIErrorCode(2);
pub const ErrEntityTooSmall: APIErrorCode = APIErrorCode(3);
pub const ErrEntityTooLarge: APIErrorCode = APIErrorCode(4);
pub const ErrPolicyTooLarge: APIErrorCode = APIErrorCode(5);
pub const ErrIncompleteBody: APIErrorCode = APIErrorCode(6);
pub const ErrInternalError: APIErrorCode = APIErrorCode(7);
pub const ErrInvalidAccessKeyID: APIErrorCode = APIErrorCode(8);
pub const ErrAccessKeyDisabled: APIErrorCode = APIErrorCode(9);
pub const ErrInvalidArgument: APIErrorCode = APIErrorCode(10);
pub const ErrInvalidBucketName: APIErrorCode = APIErrorCode(11);
pub const ErrInvalidDigest: APIErrorCode = APIErrorCode(12);
pub const ErrInvalidRange: APIErrorCode = APIErrorCode(13);
pub const ErrInvalidRangePartNumber: APIErrorCode = APIErrorCode(14);
pub const ErrInvalidCopyPartRange: APIErrorCode = APIErrorCode(15);
pub const ErrInvalidCopyPartRangeSource: APIErrorCode = APIErrorCode(16);
pub const ErrInvalidMaxKeys: APIErrorCode = APIErrorCode(17);
pub const ErrInvalidEncodingMethod: APIErrorCode = APIErrorCode(18);
pub const ErrInvalidMaxUploads: APIErrorCode = APIErrorCode(19);
pub const ErrInvalidMaxParts: APIErrorCode = APIErrorCode(20);
pub const ErrInvalidPartNumberMarker: APIErrorCode = APIErrorCode(21);
pub const ErrInvalidPartNumber: APIErrorCode = APIErrorCode(22);
pub const ErrInvalidRequestBody: APIErrorCode = APIErrorCode(23);
pub const ErrInvalidCopySource: APIErrorCode = APIErrorCode(24);
pub const ErrInvalidMetadataDirective: APIErrorCode = APIErrorCode(25);
pub const ErrInvalidCopyDest: APIErrorCode = APIErrorCode(26);
pub const ErrInvalidPolicyDocument: APIErrorCode = APIErrorCode(27);
pub const ErrInvalidObjectState: APIErrorCode = APIErrorCode(28);
pub const ErrMalformedXML: APIErrorCode = APIErrorCode(29);
pub const ErrMissingContentLength: APIErrorCode = APIErrorCode(30);
pub const ErrMissingContentMD5: APIErrorCode = APIErrorCode(31);
pub const ErrMissingRequestBodyError: APIErrorCode = APIErrorCode(32);
pub const ErrMissingSecurityHeader: APIErrorCode = APIErrorCode(33);
pub const ErrNoSuchBucket: APIErrorCode = APIErrorCode(34);
pub const ErrNoSuchBucketPolicy: APIErrorCode = APIErrorCode(35);
pub const ErrNoSuchBucketLifecycle: APIErrorCode = APIErrorCode(36);
pub const ErrNoSuchLifecycleConfiguration: APIErrorCode = APIErrorCode(37);
pub const ErrInvalidLifecycleWithObjectLock: APIErrorCode = APIErrorCode(38);
pub const ErrNoSuchBucketSSEConfig: APIErrorCode = APIErrorCode(39);
pub const ErrNoSuchCORSConfiguration: APIErrorCode = APIErrorCode(40);
pub const ErrNoSuchWebsiteConfiguration: APIErrorCode = APIErrorCode(41);
pub const ErrReplicationConfigurationNotFoundError: APIErrorCode = APIErrorCode(42);
pub const ErrRemoteDestinationNotFoundError: APIErrorCode = APIErrorCode(43);
pub const ErrReplicationDestinationMissingLock: APIErrorCode = APIErrorCode(44);
pub const ErrRemoteTargetNotFoundError: APIErrorCode = APIErrorCode(45);
pub const ErrReplicationRemoteConnectionError: APIErrorCode = APIErrorCode(46);
pub const ErrReplicationBandwidthLimitError: APIErrorCode = APIErrorCode(47);
pub const ErrBucketRemoteIdenticalToSource: APIErrorCode = APIErrorCode(48);
pub const ErrBucketRemoteAlreadyExists: APIErrorCode = APIErrorCode(49);
pub const ErrBucketRemoteLabelInUse: APIErrorCode = APIErrorCode(50);
pub const ErrBucketRemoteArnTypeInvalid: APIErrorCode = APIErrorCode(51);
pub const ErrBucketRemoteArnInvalid: APIErrorCode = APIErrorCode(52);
pub const ErrBucketRemoteRemoveDisallowed: APIErrorCode = APIErrorCode(53);
pub const ErrRemoteTargetNotVersionedError: APIErrorCode = APIErrorCode(54);
pub const ErrReplicationSourceNotVersionedError: APIErrorCode = APIErrorCode(55);
pub const ErrReplicationNeedsVersioningError: APIErrorCode = APIErrorCode(56);
pub const ErrReplicationBucketNeedsVersioningError: APIErrorCode = APIErrorCode(57);
pub const ErrReplicationDenyEditError: APIErrorCode = APIErrorCode(58);
pub const ErrRemoteTargetDenyAddError: APIErrorCode = APIErrorCode(59);
pub const ErrReplicationNoExistingObjects: APIErrorCode = APIErrorCode(60);
pub const ErrReplicationValidationError: APIErrorCode = APIErrorCode(61);
pub const ErrReplicationPermissionCheckError: APIErrorCode = APIErrorCode(62);
pub const ErrObjectRestoreAlreadyInProgress: APIErrorCode = APIErrorCode(63);
pub const ErrNoSuchKey: APIErrorCode = APIErrorCode(64);
pub const ErrNoSuchUpload: APIErrorCode = APIErrorCode(65);
pub const ErrInvalidVersionID: APIErrorCode = APIErrorCode(66);
pub const ErrNoSuchVersion: APIErrorCode = APIErrorCode(67);
pub const ErrNotImplemented: APIErrorCode = APIErrorCode(68);
pub const ErrPreconditionFailed: APIErrorCode = APIErrorCode(69);
pub const ErrRequestTimeTooSkewed: APIErrorCode = APIErrorCode(70);
pub const ErrSignatureDoesNotMatch: APIErrorCode = APIErrorCode(71);
pub const ErrMethodNotAllowed: APIErrorCode = APIErrorCode(72);
pub const ErrInvalidPart: APIErrorCode = APIErrorCode(73);
pub const ErrInvalidPartOrder: APIErrorCode = APIErrorCode(74);
pub const ErrMissingPart: APIErrorCode = APIErrorCode(75);
pub const ErrAuthorizationHeaderMalformed: APIErrorCode = APIErrorCode(76);
pub const ErrMalformedPOSTRequest: APIErrorCode = APIErrorCode(77);
pub const ErrPOSTFileRequired: APIErrorCode = APIErrorCode(78);
pub const ErrSignatureVersionNotSupported: APIErrorCode = APIErrorCode(79);
pub const ErrBucketNotEmpty: APIErrorCode = APIErrorCode(80);
pub const ErrAllAccessDisabled: APIErrorCode = APIErrorCode(81);
pub const ErrPolicyInvalidVersion: APIErrorCode = APIErrorCode(82);
pub const ErrMissingFields: APIErrorCode = APIErrorCode(83);
pub const ErrMissingCredTag: APIErrorCode = APIErrorCode(84);
pub const ErrCredMalformed: APIErrorCode = APIErrorCode(85);
pub const ErrInvalidRegion: APIErrorCode = APIErrorCode(86);
pub const ErrInvalidServiceS3: APIErrorCode = APIErrorCode(87);
pub const ErrInvalidServiceSTS: APIErrorCode = APIErrorCode(88);
pub const ErrInvalidRequestVersion: APIErrorCode = APIErrorCode(89);
pub const ErrMissingSignTag: APIErrorCode = APIErrorCode(90);
pub const ErrMissingSignHeadersTag: APIErrorCode = APIErrorCode(91);
pub const ErrMalformedDate: APIErrorCode = APIErrorCode(92);
pub const ErrMalformedPresignedDate: APIErrorCode = APIErrorCode(93);
pub const ErrMalformedCredentialDate: APIErrorCode = APIErrorCode(94);
pub const ErrMalformedExpires: APIErrorCode = APIErrorCode(95);
pub const ErrNegativeExpires: APIErrorCode = APIErrorCode(96);
pub const ErrAuthHeaderEmpty: APIErrorCode = APIErrorCode(97);
pub const ErrExpiredPresignRequest: APIErrorCode = APIErrorCode(98);
pub const ErrRequestNotReadyYet: APIErrorCode = APIErrorCode(99);
pub const ErrUnsignedHeaders: APIErrorCode = APIErrorCode(100);
pub const ErrMissingDateHeader: APIErrorCode = APIErrorCode(101);
pub const ErrInvalidQuerySignatureAlgo: APIErrorCode = APIErrorCode(102);
pub const ErrInvalidQueryParams: APIErrorCode = APIErrorCode(103);
pub const ErrBucketAlreadyOwnedByYou: APIErrorCode = APIErrorCode(104);
pub const ErrInvalidDuration: APIErrorCode = APIErrorCode(105);
pub const ErrBucketAlreadyExists: APIErrorCode = APIErrorCode(106);
pub const ErrMetadataTooLarge: APIErrorCode = APIErrorCode(107);
pub const ErrUnsupportedMetadata: APIErrorCode = APIErrorCode(108);
pub const ErrUnsupportedHostHeader: APIErrorCode = APIErrorCode(109);
pub const ErrMaximumExpires: APIErrorCode = APIErrorCode(110);
pub const ErrSlowDownRead: APIErrorCode = APIErrorCode(111);
pub const ErrSlowDownWrite: APIErrorCode = APIErrorCode(112);
pub const ErrMaxVersionsExceeded: APIErrorCode = APIErrorCode(113);
pub const ErrInvalidPrefixMarker: APIErrorCode = APIErrorCode(114);
pub const ErrBadRequest: APIErrorCode = APIErrorCode(115);
pub const ErrKeyTooLongError: APIErrorCode = APIErrorCode(116);
pub const ErrInvalidBucketObjectLockConfiguration: APIErrorCode = APIErrorCode(117);
pub const ErrObjectLockConfigurationNotFound: APIErrorCode = APIErrorCode(118);
pub const ErrObjectLockConfigurationNotAllowed: APIErrorCode = APIErrorCode(119);
pub const ErrNoSuchObjectLockConfiguration: APIErrorCode = APIErrorCode(120);
pub const ErrObjectLocked: APIErrorCode = APIErrorCode(121);
pub const ErrInvalidRetentionDate: APIErrorCode = APIErrorCode(122);
pub const ErrPastObjectLockRetainDate: APIErrorCode = APIErrorCode(123);
pub const ErrUnknownWORMModeDirective: APIErrorCode = APIErrorCode(124);
pub const ErrBucketTaggingNotFound: APIErrorCode = APIErrorCode(125);
pub const ErrObjectLockInvalidHeaders: APIErrorCode = APIErrorCode(126);
pub const ErrInvalidTagDirective: APIErrorCode = APIErrorCode(127);
pub const ErrPolicyAlreadyAttached: APIErrorCode = APIErrorCode(128);
pub const ErrPolicyNotAttached: APIErrorCode = APIErrorCode(129);
pub const ErrExcessData: APIErrorCode = APIErrorCode(130);
pub const ErrPolicyInvalidName: APIErrorCode = APIErrorCode(131);
pub const ErrNoTokenRevokeType: APIErrorCode = APIErrorCode(132);
pub const ErrAdminOpenIDNotEnabled: APIErrorCode = APIErrorCode(133);
pub const ErrAdminNoSuchAccessKey: APIErrorCode = APIErrorCode(134);
    // Add new error codes here.

    // SSE-S3/SSE-KMS related API errors
pub const ErrInvalidEncryptionMethod: APIErrorCode = APIErrorCode(135);
pub const ErrInvalidEncryptionKeyID: APIErrorCode = APIErrorCode(136);

    // Server-Side-Encryption (with Customer provided key) related API errors.
pub const ErrInsecureSSECustomerRequest: APIErrorCode = APIErrorCode(137);
pub const ErrSSEMultipartEncrypted: APIErrorCode = APIErrorCode(138);
pub const ErrSSEEncryptedObject: APIErrorCode = APIErrorCode(139);
pub const ErrInvalidEncryptionParameters: APIErrorCode = APIErrorCode(140);
pub const ErrInvalidEncryptionParametersSSEC: APIErrorCode = APIErrorCode(141);

pub const ErrInvalidSSECustomerAlgorithm: APIErrorCode = APIErrorCode(142);
pub const ErrInvalidSSECustomerKey: APIErrorCode = APIErrorCode(143);
pub const ErrMissingSSECustomerKey: APIErrorCode = APIErrorCode(144);
pub const ErrMissingSSECustomerKeyMD5: APIErrorCode = APIErrorCode(145);
pub const ErrSSECustomerKeyMD5Mismatch: APIErrorCode = APIErrorCode(146);
pub const ErrInvalidSSECustomerParameters: APIErrorCode = APIErrorCode(147);
pub const ErrIncompatibleEncryptionMethod: APIErrorCode = APIErrorCode(148);
pub const ErrKMSNotConfigured: APIErrorCode = APIErrorCode(149);
pub const ErrKMSKeyNotFoundException: APIErrorCode = APIErrorCode(150);
pub const ErrKMSDefaultKeyAlreadyConfigured: APIErrorCode = APIErrorCode(151);

pub const ErrNoAccessKey: APIErrorCode = APIErrorCode(152);
pub const ErrInvalidToken: APIErrorCode = APIErrorCode(153);

    // Bucket notification related errors.
pub const ErrEventNotification: APIErrorCode = APIErrorCode(154);
pub const ErrARNNotification: APIErrorCode = APIErrorCode(155);
pub const ErrRegionNotification: APIErrorCode = APIErrorCode(156);
pub const ErrOverlappingFilterNotification: APIErrorCode = APIErrorCode(157);
pub const ErrFilterNameInvalid: APIErrorCode = APIErrorCode(158);
pub const ErrFilterNamePrefix: APIErrorCode = APIErrorCode(159);
pub const ErrFilterNameSuffix: APIErrorCode = APIErrorCode(160);
pub const ErrFilterValueInvalid: APIErrorCode = APIErrorCode(161);
pub const ErrOverlappingConfigs: APIErrorCode = APIErrorCode(162);
pub const ErrUnsupportedNotification: APIErrorCode = APIErrorCode(163);

    // S3 extended errors.
pub const ErrContentSHA256Mismatch: APIErrorCode = APIErrorCode(164);
pub const ErrContentChecksumMismatch: APIErrorCode = APIErrorCode(165);

    // Add new extended error codes here.

    // s3.lite extended errors.
pub const ErrStorageFull: APIErrorCode = APIErrorCode(166);
pub const ErrRequestBodyParse: APIErrorCode = APIErrorCode(167);
pub const ErrObjectExistsAsDirectory: APIErrorCode = APIErrorCode(168);
pub const ErrInvalidObjectName: APIErrorCode = APIErrorCode(169);
pub const ErrInvalidObjectNamePrefixSlash: APIErrorCode = APIErrorCode(170);
pub const ErrInvalidResourceName: APIErrorCode = APIErrorCode(171);
pub const ErrInvalidLifecycleQueryParameter: APIErrorCode = APIErrorCode(172);
pub const ErrServerNotInitialized: APIErrorCode = APIErrorCode(173);
pub const ErrBucketMetadataNotInitialized: APIErrorCode = APIErrorCode(174);
pub const ErrRequestTimedout: APIErrorCode = APIErrorCode(175);
pub const ErrClientDisconnected: APIErrorCode = APIErrorCode(176);
pub const ErrTooManyRequests: APIErrorCode = APIErrorCode(177);
pub const ErrInvalidRequest: APIErrorCode = APIErrorCode(178);
pub const ErrTransitionStorageClassNotFoundError: APIErrorCode = APIErrorCode(179);
    // s3.lite storage class error codes
pub const ErrInvalidStorageClass: APIErrorCode = APIErrorCode(180);
pub const ErrBackendDown: APIErrorCode = APIErrorCode(181);
    // Add new extended error codes here.
    // Please open a https://issues before adding
    // new error codes here.

pub const ErrMalformedJSON: APIErrorCode = APIErrorCode(182);
pub const ErrAdminNoSuchUser: APIErrorCode = APIErrorCode(183);
pub const ErrAdminNoSuchUserLDAPWarn: APIErrorCode = APIErrorCode(184);
pub const ErrAdminLDAPExpectedLoginName: APIErrorCode = APIErrorCode(185);
pub const ErrAdminNoSuchGroup: APIErrorCode = APIErrorCode(186);
pub const ErrAdminGroupNotEmpty: APIErrorCode = APIErrorCode(187);
pub const ErrAdminGroupDisabled: APIErrorCode = APIErrorCode(188);
pub const ErrAdminInvalidGroupName: APIErrorCode = APIErrorCode(189);
pub const ErrAdminNoSuchJob: APIErrorCode = APIErrorCode(190);
pub const ErrAdminNoSuchPolicy: APIErrorCode = APIErrorCode(191);
pub const ErrAdminPolicyChangeAlreadyApplied: APIErrorCode = APIErrorCode(192);
pub const ErrAdminInvalidArgument: APIErrorCode = APIErrorCode(193);
pub const ErrAdminInvalidAccessKey: APIErrorCode = APIErrorCode(194);
pub const ErrAdminInvalidSecretKey: APIErrorCode = APIErrorCode(195);
pub const ErrAdminConfigNoQuorum: APIErrorCode = APIErrorCode(196);
pub const ErrAdminConfigTooLarge: APIErrorCode = APIErrorCode(197);
pub const ErrAdminConfigBadJSON: APIErrorCode = APIErrorCode(198);
pub const ErrAdminNoSuchConfigTarget: APIErrorCode = APIErrorCode(199);
pub const ErrAdminConfigEnvOverridden: APIErrorCode = APIErrorCode(200);
pub const ErrAdminConfigDuplicateKeys: APIErrorCode = APIErrorCode(201);
pub const ErrAdminConfigInvalidIDPType: APIErrorCode = APIErrorCode(202);
pub const ErrAdminConfigLDAPNonDefaultConfigName: APIErrorCode = APIErrorCode(203);
pub const ErrAdminConfigLDAPValidation: APIErrorCode = APIErrorCode(204);
pub const ErrAdminConfigIDPCfgNameAlreadyExists: APIErrorCode = APIErrorCode(205);
pub const ErrAdminConfigIDPCfgNameDoesNotExist: APIErrorCode = APIErrorCode(206);
pub const ErrInsecureClientRequest: APIErrorCode = APIErrorCode(207);
pub const ErrObjectTampered: APIErrorCode = APIErrorCode(208);
pub const ErrAdminLDAPNotEnabled: APIErrorCode = APIErrorCode(209);

    // Site-Replication errors
pub const ErrSiteReplicationInvalidRequest: APIErrorCode = APIErrorCode(210);
pub const ErrSiteReplicationPeerResp: APIErrorCode = APIErrorCode(211);
pub const ErrSiteReplicationBackendIssue: APIErrorCode = APIErrorCode(212);
pub const ErrSiteReplicationServiceAccountError: APIErrorCode = APIErrorCode(213);
pub const ErrSiteReplicationBucketConfigError: APIErrorCode = APIErrorCode(214);
pub const ErrSiteReplicationBucketMetaError: APIErrorCode = APIErrorCode(215);
pub const ErrSiteReplicationIAMError: APIErrorCode = APIErrorCode(216);
pub const ErrSiteReplicationConfigMissing: APIErrorCode = APIErrorCode(217);
pub const ErrSiteReplicationIAMConfigMismatch: APIErrorCode = APIErrorCode(218);

    // Pool rebalance errors
pub const ErrAdminRebalanceAlreadyStarted: APIErrorCode = APIErrorCode(219);
pub const ErrAdminRebalanceNotStarted: APIErrorCode = APIErrorCode(220);

    // Bucket Quota error codes
pub const ErrAdminBucketQuotaExceeded: APIErrorCode = APIErrorCode(221);
pub const ErrAdminNoSuchQuotaConfiguration: APIErrorCode = APIErrorCode(222);

pub const ErrHealNotImplemented: APIErrorCode = APIErrorCode(223);
pub const ErrHealNoSuchProcess: APIErrorCode = APIErrorCode(224);
pub const ErrHealInvalidClientToken: APIErrorCode = APIErrorCode(225);
pub const ErrHealMissingBucket: APIErrorCode = APIErrorCode(226);
pub const ErrHealAlreadyRunning: APIErrorCode = APIErrorCode(227);
pub const ErrHealOverlappingPaths: APIErrorCode = APIErrorCode(228);
pub const ErrIncorrectContinuationToken: APIErrorCode = APIErrorCode(229);

    // S3 Select Errors
pub const ErrEmptyRequestBody: APIErrorCode = APIErrorCode(230);
pub const ErrUnsupportedFunction: APIErrorCode = APIErrorCode(231);
pub const ErrInvalidExpressionType: APIErrorCode = APIErrorCode(232);
pub const ErrBusy: APIErrorCode = APIErrorCode(233);
pub const ErrUnauthorizedAccess: APIErrorCode = APIErrorCode(234);
pub const ErrExpressionTooLong: APIErrorCode = APIErrorCode(235);
pub const ErrIllegalSQLFunctionArgument: APIErrorCode = APIErrorCode(236);
pub const ErrInvalidKeyPath: APIErrorCode = APIErrorCode(237);
pub const ErrInvalidCompressionFormat: APIErrorCode = APIErrorCode(238);
pub const ErrInvalidFileHeaderInfo: APIErrorCode = APIErrorCode(239);
pub const ErrInvalidJSONType: APIErrorCode = APIErrorCode(240);
pub const ErrInvalidQuoteFields: APIErrorCode = APIErrorCode(241);
pub const ErrInvalidRequestParameter: APIErrorCode = APIErrorCode(242);
pub const ErrInvalidDataType: APIErrorCode = APIErrorCode(243);
pub const ErrInvalidTextEncoding: APIErrorCode = APIErrorCode(244);
pub const ErrInvalidDataSource: APIErrorCode = APIErrorCode(245);
pub const ErrInvalidTableAlias: APIErrorCode = APIErrorCode(246);
pub const ErrMissingRequiredParameter: APIErrorCode = APIErrorCode(247);
pub const ErrObjectSerializationConflict: APIErrorCode = APIErrorCode(248);
pub const ErrUnsupportedSQLOperation: APIErrorCode = APIErrorCode(249);
pub const ErrUnsupportedSQLStructure: APIErrorCode = APIErrorCode(250);
pub const ErrUnsupportedSyntax: APIErrorCode = APIErrorCode(251);
pub const ErrUnsupportedRangeHeader: APIErrorCode = APIErrorCode(252);
pub const ErrLexerInvalidChar: APIErrorCode = APIErrorCode(253);
pub const ErrLexerInvalidOperator: APIErrorCode = APIErrorCode(254);
pub const ErrLexerInvalidLiteral: APIErrorCode = APIErrorCode(255);
pub const ErrLexerInvalidIONLiteral: APIErrorCode = APIErrorCode(256);
pub const ErrParseExpectedDatePart: APIErrorCode = APIErrorCode(257);
pub const ErrParseExpectedKeyword: APIErrorCode = APIErrorCode(258);
pub const ErrParseExpectedTokenType: APIErrorCode = APIErrorCode(259);
pub const ErrParseExpected2TokenTypes: APIErrorCode = APIErrorCode(260);
pub const ErrParseExpectedNumber: APIErrorCode = APIErrorCode(261);
pub const ErrParseExpectedRightParenBuiltinFunctionCall: APIErrorCode = APIErrorCode(262);
pub const ErrParseExpectedTypeName: APIErrorCode = APIErrorCode(263);
pub const ErrParseExpectedWhenClause: APIErrorCode = APIErrorCode(264);
pub const ErrParseUnsupportedToken: APIErrorCode = APIErrorCode(265);
pub const ErrParseUnsupportedLiteralsGroupBy: APIErrorCode = APIErrorCode(266);
pub const ErrParseExpectedMember: APIErrorCode = APIErrorCode(267);
pub const ErrParseUnsupportedSelect: APIErrorCode = APIErrorCode(268);
pub const ErrParseUnsupportedCase: APIErrorCode = APIErrorCode(269);
pub const ErrParseUnsupportedCaseClause: APIErrorCode = APIErrorCode(270);
pub const ErrParseUnsupportedAlias: APIErrorCode = APIErrorCode(271);
pub const ErrParseUnsupportedSyntax: APIErrorCode = APIErrorCode(272);
pub const ErrParseUnknownOperator: APIErrorCode = APIErrorCode(273);
pub const ErrParseMissingIdentAfterAt: APIErrorCode = APIErrorCode(274);
pub const ErrParseUnexpectedOperator: APIErrorCode = APIErrorCode(275);
pub const ErrParseUnexpectedTerm: APIErrorCode = APIErrorCode(276);
pub const ErrParseUnexpectedToken: APIErrorCode = APIErrorCode(277);
pub const ErrParseUnexpectedKeyword: APIErrorCode = APIErrorCode(278);
pub const ErrParseExpectedExpression: APIErrorCode = APIErrorCode(279);
pub const ErrParseExpectedLeftParenAfterCast: APIErrorCode = APIErrorCode(280);
pub const ErrParseExpectedLeftParenValueConstructor: APIErrorCode = APIErrorCode(281);
pub const ErrParseExpectedLeftParenBuiltinFunctionCall: APIErrorCode = APIErrorCode(282);
pub const ErrParseExpectedArgumentDelimiter: APIErrorCode = APIErrorCode(283);
pub const ErrParseCastArity: APIErrorCode = APIErrorCode(284);
pub const ErrParseInvalidTypeParam: APIErrorCode = APIErrorCode(285);
pub const ErrParseEmptySelect: APIErrorCode = APIErrorCode(286);
pub const ErrParseSelectMissingFrom: APIErrorCode = APIErrorCode(287);
pub const ErrParseExpectedIdentForGroupName: APIErrorCode = APIErrorCode(288);
pub const ErrParseExpectedIdentForAlias: APIErrorCode = APIErrorCode(289);
pub const ErrParseUnsupportedCallWithStar: APIErrorCode = APIErrorCode(290);
pub const ErrParseNonUnaryAggregateFunctionCall: APIErrorCode = APIErrorCode(291);
pub const ErrParseMalformedJoin: APIErrorCode = APIErrorCode(292);
pub const ErrParseExpectedIdentForAt: APIErrorCode = APIErrorCode(293);
pub const ErrParseAsteriskIsNotAloneInSelectList: APIErrorCode = APIErrorCode(294);
pub const ErrParseCannotMixSqbAndWildcardInSelectList: APIErrorCode = APIErrorCode(295);

pub const ErrParseInvalidContextForWildcardInSelectList: APIErrorCode = APIErrorCode(296);
pub const ErrIncorrectSQLFunctionArgumentType: APIErrorCode = APIErrorCode(297);
pub const ErrValueParseFailure: APIErrorCode = APIErrorCode(298);
pub const ErrEvaluatorInvalidArguments: APIErrorCode = APIErrorCode(299);
pub const ErrIntegerOverflow: APIErrorCode = APIErrorCode(300);
pub const ErrLikeInvalidInputs: APIErrorCode = APIErrorCode(301);
pub const ErrCastFailed: APIErrorCode = APIErrorCode(302);
pub const ErrInvalidCast: APIErrorCode = APIErrorCode(303);
pub const ErrEvaluatorInvalidTimestampFormatPattern: APIErrorCode = APIErrorCode(304);
pub const ErrEvaluatorInvalidTimestampFormatPatternSymbolForParsing: APIErrorCode = APIErrorCode(305);
pub const ErrEvaluatorTimestampFormatPatternDuplicateFields: APIErrorCode = APIErrorCode(306);
pub const ErrEvaluatorTimestampFormatPatternHourClockAmPmMismatch: APIErrorCode = APIErrorCode(307);
pub const ErrEvaluatorUnterminatedTimestampFormatPatternToken: APIErrorCode = APIErrorCode(308);
pub const ErrEvaluatorInvalidTimestampFormatPatternToken: APIErrorCode = APIErrorCode(309);
pub const ErrEvaluatorInvalidTimestampFormatPatternSymbol: APIErrorCode = APIErrorCode(310);
pub const ErrEvaluatorBindingDoesNotExist: APIErrorCode = APIErrorCode(311);
pub const ErrMissingHeaders: APIErrorCode = APIErrorCode(312);
pub const ErrInvalidColumnIndex: APIErrorCode = APIErrorCode(313);

pub const ErrAdminConfigNotificationTargetsFailed: APIErrorCode = APIErrorCode(314);
pub const ErrAdminProfilerNotEnabled: APIErrorCode = APIErrorCode(315);
pub const ErrInvalidDecompressedSize: APIErrorCode = APIErrorCode(316);
pub const ErrAddUserInvalidArgument: APIErrorCode = APIErrorCode(317);
pub const ErrAddUserValidUTF: APIErrorCode = APIErrorCode(318);
pub const ErrAdminResourceInvalidArgument: APIErrorCode = APIErrorCode(319);
pub const ErrAdminAccountNotEligible: APIErrorCode = APIErrorCode(320);
pub const ErrAccountNotEligible: APIErrorCode = APIErrorCode(321);
pub const ErrAdminServiceAccountNotFound: APIErrorCode = APIErrorCode(322);
pub const ErrPostPolicyConditionInvalidFormat: APIErrorCode = APIErrorCode(323);

pub const ErrInvalidChecksum: APIErrorCode = APIErrorCode(324);

    // Lambda functions
pub const ErrLambdaARNInvalid: APIErrorCode = APIErrorCode(325);
pub const ErrLambdaARNNotFound: APIErrorCode = APIErrorCode(326);

    // New Codes for GetObjectAttributes and GetObjectVersionAttributes
pub const ErrInvalidAttributeName: APIErrorCode = APIErrorCode(327);

pub const ErrAdminNoAccessKey: APIErrorCode = APIErrorCode(328);
pub const ErrAdminNoSecretKey: APIErrorCode = APIErrorCode(329);

pub const ErrIAMNotInitialized: APIErrorCode = APIErrorCode(330);
pub const ErrMultipartListingLegacy: APIErrorCode = APIErrorCode(331); // Reserved: legacy uploads no longer block listing.
pub const ErrMultipartListingIdentity: APIErrorCode = APIErrorCode(332);
pub const ErrSlowDown: APIErrorCode = APIErrorCode(333);

pub const apiErrCodeEnd: APIErrorCode = APIErrorCode(334); // This is used only for the testing code

#[derive(Debug, Clone, Default)]
pub struct errorCodeMap(pub HashMap<APIErrorCode, APIError>);

impl std::ops::Deref for errorCodeMap {
    type Target = HashMap<APIErrorCode, APIError>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl errorCodeMap {
    /// The `APIError` of `errCode` (`ErrInternalError` when the code has no entry), the description extended with `err`
    /// when given. When `region` is not empty the malformed-authorization-header description names the expected region.
    /// The root crate's `ToAPIErr` / `ToAPIErrWithErr` call this with the configured site region.
    pub fn ToAPIErrWithRegion(&self, errCode: APIErrorCode, err: Option<&Error>, region: &str) -> APIError {
        let mut apiErr = match self.get(&errCode) {
            Some(a) => a.clone(),
            None => self.get(&ErrInternalError).cloned().unwrap_or_default(),
        };
        if let Some(err) = err {
            apiErr.Description = format!("{} ({})", apiErr.Description, err);
        }
        if region != ""
            && errCode == ErrAuthorizationHeaderMalformed {
                apiErr.Description = format!("The authorization header is malformed; the region is wrong; expecting '{}'.", region);
                return apiErr;
            }
        apiErr
    }
}

// maxEConfigJSONSize - max size of an encrypted admin config JSON body (Go `cmd/admin-handlers.go`; used by the
// ErrAdminConfigTooLarge description below, `cmd::admin_handlers` re-exports it).
pub const maxEConfigJSONSize: usize = 262272;

// error code to APIError structure, these fields carry respective
// descriptions for all the error responses.
pub static errorCodes: LazyLock<errorCodeMap> = LazyLock::new(|| {
    let mut m: HashMap<APIErrorCode, APIError> = HashMap::new();
    m.insert(ErrInvalidCopyDest, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "This copy request is illegal because it is trying to copy an object to itself without changing the object's metadata, storage class, website redirect location or encryption attributes.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidCopySource, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Copy Source must mention the source bucket and key: sourcebucket/sourcekey.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidMetadataDirective, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Unknown metadata directive.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidStorageClass, APIError {
        Code: "InvalidStorageClass".to_string(),
        Description: "Invalid storage class.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRequestBody, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Body shouldn't be set for this request.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidMaxUploads, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Argument max-uploads must be an integer between 0 and 2147483647".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidMaxKeys, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Argument maxKeys must be an integer between 0 and 2147483647".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidEncodingMethod, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Invalid Encoding Method specified in Request".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidMaxParts, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Part number must be an integer between 1 and 10000, inclusive".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidPartNumberMarker, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Argument partNumberMarker must be an integer.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidPartNumber, APIError {
        Code: "InvalidPartNumber".to_string(),
        Description: "The requested partnumber is not satisfiable".to_string(),
        HTTPStatusCode: http_status(StatusCode::RANGE_NOT_SATISFIABLE),
        ..Default::default()
    });
    m.insert(ErrInvalidPolicyDocument, APIError {
        Code: "InvalidPolicyDocument".to_string(),
        Description: "The content of the form does not meet the conditions specified in the policy document.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAccessDenied, APIError {
        Code: "AccessDenied".to_string(),
        Description: "Access Denied.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrBadDigest, APIError {
        Code: "BadDigest".to_string(),
        Description: "The Content-MD5 you specified did not match what we received.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEntityTooSmall, APIError {
        Code: "EntityTooSmall".to_string(),
        Description: "Your proposed upload is smaller than the minimum allowed object size.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEntityTooLarge, APIError {
        Code: "EntityTooLarge".to_string(),
        Description: "Your proposed upload exceeds the maximum allowed object size.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrExcessData, APIError {
        Code: "ExcessData".to_string(),
        Description: "More data provided than indicated content length".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrPolicyInvalidName, APIError {
        Code: "PolicyInvalidName".to_string(),
        Description: "Policy name may not contain comma".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminOpenIDNotEnabled, APIError {
        Code: "OpenIDNotEnabled".to_string(),
        Description: "No enabled OpenID Connect identity providers".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrPolicyTooLarge, APIError {
        Code: "PolicyTooLarge".to_string(),
        Description: "Policy exceeds the maximum allowed document size.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIncompleteBody, APIError {
        Code: "IncompleteBody".to_string(),
        Description: "You did not provide the number of bytes specified by the Content-Length HTTP header.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInternalError, APIError {
        Code: "InternalError".to_string(),
        Description: "We encountered an internal error, please try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::INTERNAL_SERVER_ERROR),
        ..Default::default()
    });
    m.insert(ErrInvalidAccessKeyID, APIError {
        Code: "InvalidAccessKeyId".to_string(),
        Description: "The Access Key Id you provided does not exist in our records.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrAccessKeyDisabled, APIError {
        Code: "InvalidAccessKeyId".to_string(),
        Description: "Your account is disabled; please contact your administrator.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrInvalidArgument, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Invalid argument".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidBucketName, APIError {
        Code: "InvalidBucketName".to_string(),
        Description: "The specified bucket is not valid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidDigest, APIError {
        Code: "InvalidDigest".to_string(),
        Description: "The Content-Md5 you specified is not valid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRange, APIError {
        Code: "InvalidRange".to_string(),
        Description: "The requested range is not satisfiable".to_string(),
        HTTPStatusCode: http_status(StatusCode::RANGE_NOT_SATISFIABLE),
        ..Default::default()
    });
    m.insert(ErrInvalidRangePartNumber, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Cannot specify both Range header and partNumber query parameter".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedXML, APIError {
        Code: "MalformedXML".to_string(),
        Description: "The XML you provided was not well-formed or did not validate against our published schema.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingContentLength, APIError {
        Code: "MissingContentLength".to_string(),
        Description: "You must provide the Content-Length HTTP header.".to_string(),
        HTTPStatusCode: http_status(StatusCode::LENGTH_REQUIRED),
        ..Default::default()
    });
    m.insert(ErrMissingContentMD5, APIError {
        Code: "MissingContentMD5".to_string(),
        Description: "Missing or invalid required header for this request: Content-Md5 or Amz-Content-Checksum".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingSecurityHeader, APIError {
        Code: "MissingSecurityHeader".to_string(),
        Description: "Your request was missing a required header".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingRequestBodyError, APIError {
        Code: "MissingRequestBodyError".to_string(),
        Description: "Request body is empty.".to_string(),
        HTTPStatusCode: http_status(StatusCode::LENGTH_REQUIRED),
        ..Default::default()
    });
    m.insert(ErrNoSuchBucket, APIError {
        Code: "NoSuchBucket".to_string(),
        Description: "The specified bucket does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchBucketPolicy, APIError {
        Code: "NoSuchBucketPolicy".to_string(),
        Description: "The bucket policy does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchBucketLifecycle, APIError {
        Code: "NoSuchBucketLifecycle".to_string(),
        Description: "The bucket lifecycle configuration does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchLifecycleConfiguration, APIError {
        Code: "NoSuchLifecycleConfiguration".to_string(),
        Description: "The lifecycle configuration does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrInvalidLifecycleWithObjectLock, APIError {
        Code: "InvalidLifecycleWithObjectLock".to_string(),
        Description: "The lifecycle configuration containing MaxNoncurrentVersions is not supported with object locking".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrNoSuchBucketSSEConfig, APIError {
        Code: "ServerSideEncryptionConfigurationNotFoundError".to_string(),
        Description: "The server side encryption configuration was not found".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchKey, APIError {
        Code: "NoSuchKey".to_string(),
        Description: "The specified key does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchUpload, APIError {
        Code: "NoSuchUpload".to_string(),
        Description: "The specified multipart upload does not exist. The upload ID may be invalid, or the upload may have been aborted or completed.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrInvalidVersionID, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Invalid version id specified".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrNoSuchVersion, APIError {
        Code: "NoSuchVersion".to_string(),
        Description: "The specified version does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNotImplemented, APIError {
        Code: "NotImplemented".to_string(),
        Description: "A header you provided implies functionality that is not implemented".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    m.insert(ErrPreconditionFailed, APIError {
        Code: "PreconditionFailed".to_string(),
        Description: "At least one of the pre-conditions you specified did not hold".to_string(),
        HTTPStatusCode: http_status(StatusCode::PRECONDITION_FAILED),
        ..Default::default()
    });
    m.insert(ErrRequestTimeTooSkewed, APIError {
        Code: "RequestTimeTooSkewed".to_string(),
        Description: "The difference between the request time and the server's time is too large.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrSignatureDoesNotMatch, APIError {
        Code: "SignatureDoesNotMatch".to_string(),
        Description: "The request signature we calculated does not match the signature you provided. Check your key and signing method.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrMethodNotAllowed, APIError {
        Code: "MethodNotAllowed".to_string(),
        Description: "The specified method is not allowed against this resource.".to_string(),
        HTTPStatusCode: http_status(StatusCode::METHOD_NOT_ALLOWED),
        ..Default::default()
    });
    m.insert(ErrInvalidPart, APIError {
        Code: "InvalidPart".to_string(),
        Description: "One or more of the specified parts could not be found.  The part may not have been uploaded, or the specified entity tag may not match the part's entity tag.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingPart, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "You must specify at least one part".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidPartOrder, APIError {
        Code: "InvalidPartOrder".to_string(),
        Description: "The list of parts was not in ascending order. The parts list must be specified in order by part number.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidObjectState, APIError {
        Code: "InvalidObjectState".to_string(),
        Description: "The operation is not valid for the current state of the object.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrAuthorizationHeaderMalformed, APIError {
        Code: "AuthorizationHeaderMalformed".to_string(),
        Description: "The authorization header is malformed; the region is wrong; expecting 'us-east-1'.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedPOSTRequest, APIError {
        Code: "MalformedPOSTRequest".to_string(),
        Description: "The body of your POST request is not well-formed multipart/form-data.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrPOSTFileRequired, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "POST requires exactly one file upload per request.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSignatureVersionNotSupported, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "The authorization mechanism you have provided is not supported. Please use AWS4-HMAC-SHA256.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketNotEmpty, APIError {
        Code: "BucketNotEmpty".to_string(),
        Description: "The bucket you tried to delete is not empty".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrBucketAlreadyExists, APIError {
        Code: "BucketAlreadyExists".to_string(),
        Description: "The requested bucket name is not available. The bucket namespace is shared by all users of the system. Please select a different name and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrAllAccessDisabled, APIError {
        Code: "AllAccessDisabled".to_string(),
        Description: "All access to this resource has been disabled.".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrPolicyInvalidVersion, APIError {
        Code: "MalformedPolicy".to_string(),
        Description: "The policy must contain a valid version string".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingFields, APIError {
        Code: "MissingFields".to_string(),
        Description: "Missing fields in request.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingCredTag, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Missing Credential field for this request.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrCredMalformed, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "Error parsing the X-Amz-Credential parameter; the Credential is mal-formed; expecting \"<YOUR-AKID>/YYYYMMDD/REGION/SERVICE/aws4_request\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedDate, APIError {
        Code: "MalformedDate".to_string(),
        Description: "Invalid date format header, expected to be in ISO8601, RFC1123 or RFC1123Z time format.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedPresignedDate, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "X-Amz-Date must be in the ISO8601 Long Format \"yyyyMMdd'T'HHmmss'Z'\"".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedCredentialDate, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "Error parsing the X-Amz-Credential parameter; incorrect date format. This date in the credential must be in the format \"yyyyMMdd\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRegion, APIError {
        Code: "InvalidRegion".to_string(),
        Description: "Region does not match.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidServiceS3, APIError {
        Code: "AuthorizationParametersError".to_string(),
        Description: "Error parsing the Credential/X-Amz-Credential parameter; incorrect service. This endpoint belongs to \"s3\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidServiceSTS, APIError {
        Code: "AuthorizationParametersError".to_string(),
        Description: "Error parsing the Credential parameter; incorrect service. This endpoint belongs to \"sts\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRequestVersion, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "Error parsing the X-Amz-Credential parameter; incorrect terminal. This endpoint uses \"aws4_request\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingSignTag, APIError {
        Code: "AccessDenied".to_string(),
        Description: "Signature header missing Signature field.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingSignHeadersTag, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Signature header missing SignedHeaders field.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMalformedExpires, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "X-Amz-Expires should be a number".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrNegativeExpires, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "X-Amz-Expires must be non-negative".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAuthHeaderEmpty, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Authorization header is invalid -- one and only one ' ' (space) required.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingDateHeader, APIError {
        Code: "AccessDenied".to_string(),
        Description: "AWS authentication requires a valid Date or x-amz-date header".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidQuerySignatureAlgo, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "X-Amz-Algorithm only supports \"AWS4-HMAC-SHA256\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrExpiredPresignRequest, APIError {
        Code: "AccessDenied".to_string(),
        Description: "Request has expired".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrRequestNotReadyYet, APIError {
        Code: "AccessDenied".to_string(),
        Description: "Request is not valid yet".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrSlowDownRead, APIError {
        Code: "SlowDownRead".to_string(),
        Description: "Resource requested is unreadable, please reduce your request rate".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSlowDownWrite, APIError {
        Code: "SlowDownWrite".to_string(),
        Description: "Resource requested is unwritable, please reduce your request rate".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrMaxVersionsExceeded, APIError {
        Code: "MaxVersionsExceeded".to_string(),
        Description: "You've exceeded the limit on the number of versions you can create on this object".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidPrefixMarker, APIError {
        Code: "InvalidPrefixMarker".to_string(),
        Description: "Invalid marker prefix combination".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBadRequest, APIError {
        Code: "BadRequest".to_string(),
        Description: "400 BadRequest".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrKeyTooLongError, APIError {
        Code: "KeyTooLongError".to_string(),
        Description: "Your key is too long".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsignedHeaders, APIError {
        Code: "AccessDenied".to_string(),
        Description: "There were headers present in the request which were not signed".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidQueryParams, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "Query-string authentication version 4 requires the X-Amz-Algorithm, X-Amz-Credential, X-Amz-Signature, X-Amz-Date, X-Amz-SignedHeaders, and X-Amz-Expires parameters.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketAlreadyOwnedByYou, APIError {
        Code: "BucketAlreadyOwnedByYou".to_string(),
        Description: "Your previous request to create the named bucket succeeded and you already own it.".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrInvalidDuration, APIError {
        Code: "InvalidDuration".to_string(),
        Description: "Duration provided in the request is invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidBucketObjectLockConfiguration, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Bucket is missing ObjectLockConfiguration".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketTaggingNotFound, APIError {
        Code: "NoSuchTagSet".to_string(),
        Description: "The TagSet does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrObjectLockConfigurationNotFound, APIError {
        Code: "ObjectLockConfigurationNotFoundError".to_string(),
        Description: "Object Lock configuration does not exist for this bucket".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrObjectLockConfigurationNotAllowed, APIError {
        Code: "InvalidBucketState".to_string(),
        Description: "Object Lock configuration cannot be enabled on existing buckets".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrNoSuchCORSConfiguration, APIError {
        Code: "NoSuchCORSConfiguration".to_string(),
        Description: "The CORS configuration does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrNoSuchWebsiteConfiguration, APIError {
        Code: "NoSuchWebsiteConfiguration".to_string(),
        Description: "The specified bucket does not have a website configuration".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrReplicationConfigurationNotFoundError, APIError {
        Code: "ReplicationConfigurationNotFoundError".to_string(),
        Description: "The replication configuration was not found".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrRemoteDestinationNotFoundError, APIError {
        Code: "RemoteDestinationNotFoundError".to_string(),
        Description: "The remote destination bucket does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrReplicationDestinationMissingLock, APIError {
        Code: "ReplicationDestinationMissingLockError".to_string(),
        Description: "The replication destination bucket does not have object locking enabled".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrRemoteTargetNotFoundError, APIError {
        Code: "XMinioAdminRemoteTargetNotFoundError".to_string(),
        Description: "The remote target does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrReplicationRemoteConnectionError, APIError {
        Code: "XMinioAdminReplicationRemoteConnectionError".to_string(),
        Description: "Remote service connection error".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrReplicationBandwidthLimitError, APIError {
        Code: "XMinioAdminReplicationBandwidthLimitError".to_string(),
        Description: "Bandwidth limit for remote target must be at least 100MBps".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationNoExistingObjects, APIError {
        Code: "XMinioReplicationNoExistingObjects".to_string(),
        Description: "No matching ExistingObjects rule enabled".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrRemoteTargetDenyAddError, APIError {
        Code: "XMinioAdminRemoteTargetDenyAdd".to_string(),
        Description: "Cannot add remote target endpoint since this server is in a cluster replication setup".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationDenyEditError, APIError {
        Code: "XMinioReplicationDenyEdit".to_string(),
        Description: "Cannot alter local replication config since this server is in a cluster replication setup".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteIdenticalToSource, APIError {
        Code: "XMinioAdminRemoteIdenticalToSource".to_string(),
        Description: "The remote target cannot be identical to source".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteAlreadyExists, APIError {
        Code: "XMinioAdminBucketRemoteAlreadyExists".to_string(),
        Description: "The remote target already exists".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteLabelInUse, APIError {
        Code: "XMinioAdminBucketRemoteLabelInUse".to_string(),
        Description: "The remote target with this label already exists".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteRemoveDisallowed, APIError {
        Code: "XMinioAdminRemoteRemoveDisallowed".to_string(),
        Description: "This ARN is in use by an existing configuration".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteArnTypeInvalid, APIError {
        Code: "XMinioAdminRemoteARNTypeInvalid".to_string(),
        Description: "The bucket remote ARN type is not valid".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBucketRemoteArnInvalid, APIError {
        Code: "XMinioAdminRemoteArnInvalid".to_string(),
        Description: "The bucket remote ARN does not have correct format".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrRemoteTargetNotVersionedError, APIError {
        Code: "RemoteTargetNotVersionedError".to_string(),
        Description: "The remote target does not have versioning enabled".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationSourceNotVersionedError, APIError {
        Code: "ReplicationSourceNotVersionedError".to_string(),
        Description: "The replication source does not have versioning enabled".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationNeedsVersioningError, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Versioning must be 'Enabled' on the bucket to apply a replication configuration".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationBucketNeedsVersioningError, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Versioning must be 'Enabled' on the bucket to add a replication target".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationValidationError, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Replication validation failed on target".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrReplicationPermissionCheckError, APIError {
        Code: "ReplicationPermissionCheck".to_string(),
        Description: "X-Minio-Source-Replication-Check cannot be specified in request. Request cannot be completed".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrNoSuchObjectLockConfiguration, APIError {
        Code: "NoSuchObjectLockConfiguration".to_string(),
        Description: "The specified object does not have a ObjectLock configuration".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrObjectLocked, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Object is WORM protected and cannot be overwritten".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRetentionDate, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Date must be provided in ISO 8601 format".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrPastObjectLockRetainDate, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "the retain until date must be in the future".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnknownWORMModeDirective, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "unknown wormMode directive".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrObjectLockInvalidHeaders, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "x-amz-object-lock-retain-until-date and x-amz-object-lock-mode must both be supplied".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrObjectRestoreAlreadyInProgress, APIError {
        Code: "RestoreAlreadyInProgress".to_string(),
        Description: "Object restore is already in progress".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrTransitionStorageClassNotFoundError, APIError {
        Code: "TransitionStorageClassNotFoundError".to_string(),
        Description: "The transition storage class was not found".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });

    // Bucket notification related errors.
    m.insert(ErrEventNotification, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "A specified event is not supported for notifications.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrARNNotification, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "A specified destination ARN does not exist or is not well-formed. Verify the destination ARN.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrRegionNotification, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "A specified destination is in a different region than the bucket. You must use a destination that resides in the same region as the bucket.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrOverlappingFilterNotification, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "An object key name filtering rule defined with overlapping prefixes, overlapping suffixes, or overlapping combinations of prefixes and suffixes for the same event types.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrFilterNameInvalid, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "filter rule name must be either prefix or suffix".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrFilterNamePrefix, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Cannot specify more than one prefix rule in a filter.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrFilterNameSuffix, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Cannot specify more than one suffix rule in a filter.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrFilterValueInvalid, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Size of filter rule value cannot exceed 1024 bytes in UTF-8 representation".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrOverlappingConfigs, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Configurations overlap. Configurations on the same bucket cannot share a common event type.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedNotification, APIError {
        Code: "UnsupportedNotification".to_string(),
        Description: "s3.lite does not support Topic or Cloud Function based notifications.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidCopyPartRange, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "The x-amz-copy-source-range value must be of the form bytes=first-last where first and last are the zero-based offsets of the first and last bytes to copy".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidCopyPartRangeSource, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Range specified is not valid for source object".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMetadataTooLarge, APIError {
        Code: "MetadataTooLarge".to_string(),
        Description: "Your metadata headers exceed the maximum allowed metadata size.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidTagDirective, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Unknown tag directive.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidEncryptionMethod, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Server Side Encryption with AWS KMS managed key requires HTTP header x-amz-server-side-encryption : aws:kms".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIncompatibleEncryptionMethod, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Server Side Encryption with Customer provided key is incompatible with the encryption method specified".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidEncryptionKeyID, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "The specified KMS KeyID contains unsupported characters".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInsecureSSECustomerRequest, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Requests specifying Server Side Encryption with Customer provided keys must be made over a secure connection.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSSEMultipartEncrypted, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "The multipart upload initiate requested encryption. Subsequent part requests must include the appropriate encryption parameters.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSSEEncryptedObject, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "The object was stored using a form of Server Side Encryption. The correct parameters must be provided to retrieve the object.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidEncryptionParameters, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "The encryption parameters are not applicable to this object.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidEncryptionParametersSSEC, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "SSE-C encryption parameters are not supported on replicated bucket.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidSSECustomerAlgorithm, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Requests specifying Server Side Encryption with Customer provided keys must provide a valid encryption algorithm.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidSSECustomerKey, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "The secret key was invalid for the specified algorithm.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingSSECustomerKey, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Requests specifying Server Side Encryption with Customer provided keys must provide an appropriate secret key.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingSSECustomerKeyMD5, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Requests specifying Server Side Encryption with Customer provided keys must provide the client calculated MD5 of the secret key.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSSECustomerKeyMD5Mismatch, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "The calculated MD5 hash of the key did not match the hash that was provided.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidSSECustomerParameters, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "The provided encryption parameters did not match the ones used originally.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrKMSNotConfigured, APIError {
        Code: "NotImplemented".to_string(),
        Description: "Server side encryption specified but KMS is not configured".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    m.insert(ErrKMSKeyNotFoundException, APIError {
        Code: "KMS.NotFoundException".to_string(),
        Description: "Invalid keyId".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrKMSDefaultKeyAlreadyConfigured, APIError {
        Code: "KMS.DefaultKeyAlreadyConfiguredException".to_string(),
        Description: "A default encryption already exists and cannot be changed on KMS".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrNoAccessKey, APIError {
        Code: "AccessDenied".to_string(),
        Description: "No AWSAccessKey was presented".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrInvalidToken, APIError {
        Code: "InvalidTokenId".to_string(),
        Description: "The security token included in the request is invalid".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrNoTokenRevokeType, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "No token revoke type specified and one could not be inferred from the request".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchAccessKey, APIError {
        Code: "XMinioAdminNoSuchAccessKey".to_string(),
        Description: "The specified access key does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });

    // S3 extensions.
    m.insert(ErrContentSHA256Mismatch, APIError {
        Code: "XAmzContentSHA256Mismatch".to_string(),
        Description: "The provided 'x-amz-content-sha256' header does not match what was computed.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrContentChecksumMismatch, APIError {
        Code: "XAmzContentChecksumMismatch".to_string(),
        Description: "The provided 'x-amz-checksum' header does not match what was computed.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    // s3.lite extensions.
    m.insert(ErrStorageFull, APIError {
        Code: "XMinioStorageFull".to_string(),
        Description: "Storage backend has reached its minimum free drive threshold. Please delete a few objects to proceed.".to_string(),
        HTTPStatusCode: http_status(StatusCode::INSUFFICIENT_STORAGE),
        ..Default::default()
    });
    m.insert(ErrRequestBodyParse, APIError {
        Code: "XMinioRequestBodyParse".to_string(),
        Description: "The request body failed to parse.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrObjectExistsAsDirectory, APIError {
        Code: "XMinioObjectExistsAsDirectory".to_string(),
        Description: "Object name already exists as a directory.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidObjectName, APIError {
        Code: "XMinioInvalidObjectName".to_string(),
        Description: "Object name contains unsupported characters.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidObjectNamePrefixSlash, APIError {
        Code: "XMinioInvalidObjectName".to_string(),
        Description: "Object name contains a leading slash.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidResourceName, APIError {
        Code: "XMinioInvalidResourceName".to_string(),
        Description: "Resource name contains bad components such as \"..\" or \".\".".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrServerNotInitialized, APIError {
        Code: "XMinioServerNotInitialized".to_string(),
        Description: "Server not initialized yet, please try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrIAMNotInitialized, APIError {
        Code: "XMinioIAMNotInitialized".to_string(),
        Description: "IAM sub-system not initialized yet, please try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrMultipartListingLegacy, APIError {
        Code: "MultipartListingNotReady".to_string(),
        Description: "Legacy multipart uploads prevent a complete listing. Upgrade all writers, drain old uploads and run the multipart preflight check.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrMultipartListingIdentity, APIError {
        Code: "MultipartListingMetadataInvalid".to_string(),
        Description: "Multipart upload metadata is inconsistent. Run the multipart preflight check to locate the affected storage set.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSlowDown, APIError {
        Code: "SlowDown".to_string(),
        Description: "Please reduce your request rate".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrBucketMetadataNotInitialized, APIError {
        Code: "XMinioBucketMetadataNotInitialized".to_string(),
        Description: "Bucket metadata not initialized yet, please try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrMalformedJSON, APIError {
        Code: "XMinioMalformedJSON".to_string(),
        Description: "The JSON you provided was not well-formed or did not validate against our published format.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidLifecycleQueryParameter, APIError {
        Code: "XMinioInvalidLifecycleParameter".to_string(),
        Description: "The boolean value provided for withUpdatedAt query parameter was invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchUser, APIError {
        Code: "XMinioAdminNoSuchUser".to_string(),
        Description: "The specified user does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchUserLDAPWarn, APIError {
        Code: "XMinioAdminNoSuchUser".to_string(),
        Description: "The specified user does not exist. If you meant a user in LDAP, use the LDAP user calls of the admin API".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchGroup, APIError {
        Code: "XMinioAdminNoSuchGroup".to_string(),
        Description: "The specified group does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchJob, APIError {
        Code: "XMinioAdminNoSuchJob".to_string(),
        Description: "The specified job does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrAdminGroupNotEmpty, APIError {
        Code: "XMinioAdminGroupNotEmpty".to_string(),
        Description: "The specified group is not empty - cannot remove it.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminGroupDisabled, APIError {
        Code: "XMinioAdminGroupDisabled".to_string(),
        Description: "The specified group is disabled.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchPolicy, APIError {
        Code: "XMinioAdminNoSuchPolicy".to_string(),
        Description: "The canned policy does not exist.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrAdminPolicyChangeAlreadyApplied, APIError {
        Code: "XMinioAdminPolicyChangeAlreadyApplied".to_string(),
        Description: "The specified policy change is already in effect.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    m.insert(ErrAdminInvalidArgument, APIError {
        Code: "XMinioAdminInvalidArgument".to_string(),
        Description: "Invalid arguments specified.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminInvalidAccessKey, APIError {
        Code: "XMinioAdminInvalidAccessKey".to_string(),
        Description: "The access key is invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminInvalidSecretKey, APIError {
        Code: "XMinioAdminInvalidSecretKey".to_string(),
        Description: "The secret key is invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoAccessKey, APIError {
        Code: "XMinioAdminNoAccessKey".to_string(),
        Description: "No access key was provided.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSecretKey, APIError {
        Code: "XMinioAdminNoSecretKey".to_string(),
        Description: "No secret key was provided.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigNoQuorum, APIError {
        Code: "XMinioAdminConfigNoQuorum".to_string(),
        Description: "Configuration update failed because server quorum was not met".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrAdminConfigTooLarge, APIError {
        Code: "XMinioAdminConfigTooLarge".to_string(),
        Description: format!("Configuration data provided exceeds the allowed maximum of {} bytes", maxEConfigJSONSize),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchConfigTarget, APIError {
        Code: "XMinioAdminNoSuchConfigTarget".to_string(),
        Description: "No such named configuration target exists".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigBadJSON, APIError {
        Code: "XMinioAdminConfigBadJSON".to_string(),
        Description: "JSON configuration provided is of incorrect format".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigEnvOverridden, APIError {
        Code: "XMinioAdminConfigEnvOverridden".to_string(),
        Description: "Unable to update config via Admin API due to environment variable override".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigDuplicateKeys, APIError {
        Code: "XMinioAdminConfigDuplicateKeys".to_string(),
        Description: "JSON configuration provided has objects with duplicate keys".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigInvalidIDPType, APIError {
        Code: "XMinioAdminConfigInvalidIDPType".to_string(),
        Description: format!("Invalid IDP configuration type - must be one of {}", &*s3lite_admin_types::ValidIDPConfigTypes),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigLDAPNonDefaultConfigName, APIError {
        Code: "XMinioAdminConfigLDAPNonDefaultConfigName".to_string(),
        Description: "Only a single LDAP configuration is supported - config name must be empty or `_`".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigLDAPValidation, APIError {
        Code: "XMinioAdminConfigLDAPValidation".to_string(),
        Description: "LDAP Configuration validation failed".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigIDPCfgNameAlreadyExists, APIError {
        Code: "XMinioAdminConfigIDPCfgNameAlreadyExists".to_string(),
        Description: "An IDP configuration with the given name already exists".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigIDPCfgNameDoesNotExist, APIError {
        Code: "XMinioAdminConfigIDPCfgNameDoesNotExist".to_string(),
        Description: "No such IDP configuration exists".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminConfigNotificationTargetsFailed, APIError {
        Code: "XMinioAdminNotificationTargetsTestFailed".to_string(),
        Description: "Configuration update failed due an unsuccessful attempt to connect to one or more notification servers".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminProfilerNotEnabled, APIError {
        Code: "XMinioAdminProfilerNotEnabled".to_string(),
        Description: "Unable to perform the requested operation because profiling is not enabled".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminBucketQuotaExceeded, APIError {
        Code: "XMinioAdminBucketQuotaExceeded".to_string(),
        Description: "Bucket quota exceeded".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminNoSuchQuotaConfiguration, APIError {
        Code: "XMinioAdminNoSuchQuotaConfiguration".to_string(),
        Description: "The quota configuration does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrInsecureClientRequest, APIError {
        Code: "XMinioInsecureClientRequest".to_string(),
        Description: "Cannot respond to plain-text request from TLS-encrypted server".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrRequestTimedout, APIError {
        Code: "RequestTimeout".to_string(),
        Description: "A timeout occurred while trying to lock a resource, please reduce your request rate".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrClientDisconnected, APIError {
        Code: "ClientDisconnected".to_string(),
        Description: "Client disconnected before response was ready".to_string(),
        HTTPStatusCode: 499, // No official code, use nginx value.
        ..Default::default()
    });
    m.insert(ErrTooManyRequests, APIError {
        Code: "TooManyRequests".to_string(),
        Description: "Please reduce your request rate".to_string(),
        HTTPStatusCode: http_status(StatusCode::TOO_MANY_REQUESTS),
        ..Default::default()
    });
    m.insert(ErrUnsupportedMetadata, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Your metadata headers are not supported.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedHostHeader, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Your Host header is malformed.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    // The stored object cannot be served: a server-side data condition, not a
    // successful partial read. Upstream maps it to http.StatusPartialContent
    // (since ca6b4773e, 2017), which lets SDKs accept the XML error document
    // as object content; s3.lite deliberately diverges and returns 500.
    m.insert(ErrObjectTampered, APIError {
        Code: "XMinioObjectTampered".to_string(),
        Description: TamperError::ObjectTampered.to_string(),
        HTTPStatusCode: http_status(StatusCode::INTERNAL_SERVER_ERROR),
        ..Default::default()
    });

    m.insert(ErrSiteReplicationInvalidRequest, APIError {
        Code: "XMinioSiteReplicationInvalidRequest".to_string(),
        Description: "Invalid site-replication request".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationPeerResp, APIError {
        Code: "XMinioSiteReplicationPeerResp".to_string(),
        Description: "Error received when contacting a peer site".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationBackendIssue, APIError {
        Code: "XMinioSiteReplicationBackendIssue".to_string(),
        Description: "Error when requesting object layer backend".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationServiceAccountError, APIError {
        Code: "XMinioSiteReplicationServiceAccountError".to_string(),
        Description: "Site replication related service account error".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationBucketConfigError, APIError {
        Code: "XMinioSiteReplicationBucketConfigError".to_string(),
        Description: "Error while configuring replication on a bucket".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationBucketMetaError, APIError {
        Code: "XMinioSiteReplicationBucketMetaError".to_string(),
        Description: "Error while replicating bucket metadata".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationIAMError, APIError {
        Code: "XMinioSiteReplicationIAMError".to_string(),
        Description: "Error while replicating an IAM item".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationConfigMissing, APIError {
        Code: "XMinioSiteReplicationConfigMissingError".to_string(),
        Description: "Site not found in site replication configuration".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrSiteReplicationIAMConfigMismatch, APIError {
        Code: "XMinioSiteReplicationIAMConfigMismatch".to_string(),
        Description: "IAM configuration mismatch between sites".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminRebalanceAlreadyStarted, APIError {
        Code: "XMinioAdminRebalanceAlreadyStarted".to_string(),
        Description: "Pool rebalance is already started".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrAdminRebalanceNotStarted, APIError {
        Code: "XMinioAdminRebalanceNotStarted".to_string(),
        Description: "Pool rebalance is not started".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrMaximumExpires, APIError {
        Code: "AuthorizationQueryParametersError".to_string(),
        Description: "X-Amz-Expires must be less than a week (in seconds); that is, the given X-Amz-Expires must be less than 604800 seconds".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });

    // Generic Invalid-Request error. Should be used for response errors only for unlikely
    // corner case errors for which introducing new APIErrorCode is not worth it. LogIf()
    // should be used to log the error at the source of the error for debugging purposes.
    m.insert(ErrInvalidRequest, APIError {
        Code: "InvalidRequest".to_string(),
        Description: "Invalid Request".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealNotImplemented, APIError {
        Code: "XMinioHealNotImplemented".to_string(),
        Description: "This server does not implement heal functionality.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealNoSuchProcess, APIError {
        Code: "XMinioHealNoSuchProcess".to_string(),
        Description: "No such heal process is running on the server".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealInvalidClientToken, APIError {
        Code: "XMinioHealInvalidClientToken".to_string(),
        Description: "Client token mismatch".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealMissingBucket, APIError {
        Code: "XMinioHealMissingBucket".to_string(),
        Description: "A heal start request with a non-empty object-prefix parameter requires a bucket to be specified.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealAlreadyRunning, APIError {
        Code: "XMinioHealAlreadyRunning".to_string(),
        Description: "".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrHealOverlappingPaths, APIError {
        Code: "XMinioHealOverlappingPaths".to_string(),
        Description: "".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBackendDown, APIError {
        Code: "XMinioBackendDown".to_string(),
        Description: "Remote backend is unreachable".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIncorrectContinuationToken, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "The continuation token provided is incorrect".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    // S3 Select API Errors
    m.insert(ErrEmptyRequestBody, APIError {
        Code: "EmptyRequestBody".to_string(),
        Description: "Request body cannot be empty.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedFunction, APIError {
        Code: "UnsupportedFunction".to_string(),
        Description: "Encountered an unsupported SQL function.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidDataSource, APIError {
        Code: "InvalidDataSource".to_string(),
        Description: "Invalid data source type. Only CSV and JSON are supported at this time.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidExpressionType, APIError {
        Code: "InvalidExpressionType".to_string(),
        Description: "The ExpressionType is invalid. Only SQL expressions are supported at this time.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrBusy, APIError {
        Code: "ServerBusy".to_string(),
        Description: "The service is unavailable. Please retry.".to_string(),
        HTTPStatusCode: http_status(StatusCode::SERVICE_UNAVAILABLE),
        ..Default::default()
    });
    m.insert(ErrUnauthorizedAccess, APIError {
        Code: "UnauthorizedAccess".to_string(),
        Description: "You are not authorized to perform this operation".to_string(),
        HTTPStatusCode: http_status(StatusCode::UNAUTHORIZED),
        ..Default::default()
    });
    m.insert(ErrExpressionTooLong, APIError {
        Code: "ExpressionTooLong".to_string(),
        Description: "The SQL expression is too long: The maximum byte-length for the SQL expression is 256 KB.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIllegalSQLFunctionArgument, APIError {
        Code: "IllegalSqlFunctionArgument".to_string(),
        Description: "Illegal argument was used in the SQL function.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidKeyPath, APIError {
        Code: "InvalidKeyPath".to_string(),
        Description: "Key path in the SQL expression is invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidCompressionFormat, APIError {
        Code: "InvalidCompressionFormat".to_string(),
        Description: "The file is not in a supported compression format. Only GZIP is supported at this time.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidFileHeaderInfo, APIError {
        Code: "InvalidFileHeaderInfo".to_string(),
        Description: "The FileHeaderInfo is invalid. Only NONE, USE, and IGNORE are supported.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidJSONType, APIError {
        Code: "InvalidJsonType".to_string(),
        Description: "The JsonType is invalid. Only DOCUMENT and LINES are supported at this time.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidQuoteFields, APIError {
        Code: "InvalidQuoteFields".to_string(),
        Description: "The QuoteFields is invalid. Only ALWAYS and ASNEEDED are supported.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidRequestParameter, APIError {
        Code: "InvalidRequestParameter".to_string(),
        Description: "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidDataType, APIError {
        Code: "InvalidDataType".to_string(),
        Description: "The SQL expression contains an invalid data type.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidTextEncoding, APIError {
        Code: "InvalidTextEncoding".to_string(),
        Description: "Invalid encoding type. Only UTF-8 encoding is supported at this time.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidTableAlias, APIError {
        Code: "InvalidTableAlias".to_string(),
        Description: "The SQL expression contains an invalid table alias.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingRequiredParameter, APIError {
        Code: "MissingRequiredParameter".to_string(),
        Description: "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrObjectSerializationConflict, APIError {
        Code: "ObjectSerializationConflict".to_string(),
        Description: "The SelectRequest entity can only contain one of CSV or JSON. Check the service documentation and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedSQLOperation, APIError {
        Code: "UnsupportedSqlOperation".to_string(),
        Description: "Encountered an unsupported SQL operation.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedSQLStructure, APIError {
        Code: "UnsupportedSqlStructure".to_string(),
        Description: "Encountered an unsupported SQL structure. Check the SQL Reference.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedSyntax, APIError {
        Code: "UnsupportedSyntax".to_string(),
        Description: "Encountered invalid syntax.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrUnsupportedRangeHeader, APIError {
        Code: "UnsupportedRangeHeader".to_string(),
        Description: "Range header is not supported for this operation.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLexerInvalidChar, APIError {
        Code: "LexerInvalidChar".to_string(),
        Description: "The SQL expression contains an invalid character.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLexerInvalidOperator, APIError {
        Code: "LexerInvalidOperator".to_string(),
        Description: "The SQL expression contains an invalid literal.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLexerInvalidLiteral, APIError {
        Code: "LexerInvalidLiteral".to_string(),
        Description: "The SQL expression contains an invalid operator.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLexerInvalidIONLiteral, APIError {
        Code: "LexerInvalidIONLiteral".to_string(),
        Description: "The SQL expression contains an invalid operator.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedDatePart, APIError {
        Code: "ParseExpectedDatePart".to_string(),
        Description: "Did not find the expected date part in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedKeyword, APIError {
        Code: "ParseExpectedKeyword".to_string(),
        Description: "Did not find the expected keyword in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedTokenType, APIError {
        Code: "ParseExpectedTokenType".to_string(),
        Description: "Did not find the expected token in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpected2TokenTypes, APIError {
        Code: "ParseExpected2TokenTypes".to_string(),
        Description: "Did not find the expected token in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedNumber, APIError {
        Code: "ParseExpectedNumber".to_string(),
        Description: "Did not find the expected number in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedRightParenBuiltinFunctionCall, APIError {
        Code: "ParseExpectedRightParenBuiltinFunctionCall".to_string(),
        Description: "Did not find the expected right parenthesis character in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedTypeName, APIError {
        Code: "ParseExpectedTypeName".to_string(),
        Description: "Did not find the expected type name in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedWhenClause, APIError {
        Code: "ParseExpectedWhenClause".to_string(),
        Description: "Did not find the expected WHEN clause in the SQL expression. CASE is not supported.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedToken, APIError {
        Code: "ParseUnsupportedToken".to_string(),
        Description: "The SQL expression contains an unsupported token.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedLiteralsGroupBy, APIError {
        Code: "ParseUnsupportedLiteralsGroupBy".to_string(),
        Description: "The SQL expression contains an unsupported use of GROUP BY.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedMember, APIError {
        Code: "ParseExpectedMember".to_string(),
        Description: "The SQL expression contains an unsupported use of MEMBER.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedSelect, APIError {
        Code: "ParseUnsupportedSelect".to_string(),
        Description: "The SQL expression contains an unsupported use of SELECT.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedCase, APIError {
        Code: "ParseUnsupportedCase".to_string(),
        Description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedCaseClause, APIError {
        Code: "ParseUnsupportedCaseClause".to_string(),
        Description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedAlias, APIError {
        Code: "ParseUnsupportedAlias".to_string(),
        Description: "The SQL expression contains an unsupported use of ALIAS.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedSyntax, APIError {
        Code: "ParseUnsupportedSyntax".to_string(),
        Description: "The SQL expression contains unsupported syntax.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnknownOperator, APIError {
        Code: "ParseUnknownOperator".to_string(),
        Description: "The SQL expression contains an invalid operator.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseMissingIdentAfterAt, APIError {
        Code: "ParseMissingIdentAfterAt".to_string(),
        Description: "Did not find the expected identifier after the @ symbol in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnexpectedOperator, APIError {
        Code: "ParseUnexpectedOperator".to_string(),
        Description: "The SQL expression contains an unexpected operator.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnexpectedTerm, APIError {
        Code: "ParseUnexpectedTerm".to_string(),
        Description: "The SQL expression contains an unexpected term.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnexpectedToken, APIError {
        Code: "ParseUnexpectedToken".to_string(),
        Description: "The SQL expression contains an unexpected token.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnexpectedKeyword, APIError {
        Code: "ParseUnexpectedKeyword".to_string(),
        Description: "The SQL expression contains an unexpected keyword.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedExpression, APIError {
        Code: "ParseExpectedExpression".to_string(),
        Description: "Did not find the expected SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedLeftParenAfterCast, APIError {
        Code: "ParseExpectedLeftParenAfterCast".to_string(),
        Description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedLeftParenValueConstructor, APIError {
        Code: "ParseExpectedLeftParenValueConstructor".to_string(),
        Description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedLeftParenBuiltinFunctionCall, APIError {
        Code: "ParseExpectedLeftParenBuiltinFunctionCall".to_string(),
        Description: "Did not find the expected left parenthesis in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedArgumentDelimiter, APIError {
        Code: "ParseExpectedArgumentDelimiter".to_string(),
        Description: "Did not find the expected argument delimiter in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseCastArity, APIError {
        Code: "ParseCastArity".to_string(),
        Description: "The SQL expression CAST has incorrect arity.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseInvalidTypeParam, APIError {
        Code: "ParseInvalidTypeParam".to_string(),
        Description: "The SQL expression contains an invalid parameter value.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseEmptySelect, APIError {
        Code: "ParseEmptySelect".to_string(),
        Description: "The SQL expression contains an empty SELECT.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseSelectMissingFrom, APIError {
        Code: "ParseSelectMissingFrom".to_string(),
        Description: "GROUP is not supported in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedIdentForGroupName, APIError {
        Code: "ParseExpectedIdentForGroupName".to_string(),
        Description: "GROUP is not supported in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedIdentForAlias, APIError {
        Code: "ParseExpectedIdentForAlias".to_string(),
        Description: "Did not find the expected identifier for the alias in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseUnsupportedCallWithStar, APIError {
        Code: "ParseUnsupportedCallWithStar".to_string(),
        Description: "Only COUNT with (*) as a parameter is supported in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseNonUnaryAggregateFunctionCall, APIError {
        Code: "ParseNonUnaryAggregateFunctionCall".to_string(),
        Description: "Only one argument is supported for aggregate functions in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseMalformedJoin, APIError {
        Code: "ParseMalformedJoin".to_string(),
        Description: "JOIN is not supported in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseExpectedIdentForAt, APIError {
        Code: "ParseExpectedIdentForAt".to_string(),
        Description: "Did not find the expected identifier for AT name in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseAsteriskIsNotAloneInSelectList, APIError {
        Code: "ParseAsteriskIsNotAloneInSelectList".to_string(),
        Description: "Other expressions are not allowed in the SELECT list when '*' is used without dot notation in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseCannotMixSqbAndWildcardInSelectList, APIError {
        Code: "ParseCannotMixSqbAndWildcardInSelectList".to_string(),
        Description: "Cannot mix [] and * in the same expression in a SELECT list in SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrParseInvalidContextForWildcardInSelectList, APIError {
        Code: "ParseInvalidContextForWildcardInSelectList".to_string(),
        Description: "Invalid use of * in SELECT list in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIncorrectSQLFunctionArgumentType, APIError {
        Code: "IncorrectSqlFunctionArgumentType".to_string(),
        Description: "Incorrect type of arguments in function call in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrValueParseFailure, APIError {
        Code: "ValueParseFailure".to_string(),
        Description: "Time stamp parse failure in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorInvalidArguments, APIError {
        Code: "EvaluatorInvalidArguments".to_string(),
        Description: "Incorrect number of arguments in the function call in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrIntegerOverflow, APIError {
        Code: "IntegerOverflow".to_string(),
        Description: "Int overflow or underflow in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLikeInvalidInputs, APIError {
        Code: "LikeInvalidInputs".to_string(),
        Description: "Invalid argument given to the LIKE clause in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrCastFailed, APIError {
        Code: "CastFailed".to_string(),
        Description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidCast, APIError {
        Code: "InvalidCast".to_string(),
        Description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorInvalidTimestampFormatPattern, APIError {
        Code: "EvaluatorInvalidTimestampFormatPattern".to_string(),
        Description: "Time stamp format pattern requires additional fields in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorInvalidTimestampFormatPatternSymbolForParsing, APIError {
        Code: "EvaluatorInvalidTimestampFormatPatternSymbolForParsing".to_string(),
        Description: "Time stamp format pattern contains a valid format symbol that cannot be applied to time stamp parsing in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorTimestampFormatPatternDuplicateFields, APIError {
        Code: "EvaluatorTimestampFormatPatternDuplicateFields".to_string(),
        Description: "Time stamp format pattern contains multiple format specifiers representing the time stamp field in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorTimestampFormatPatternHourClockAmPmMismatch, APIError {
        Code: "EvaluatorUnterminatedTimestampFormatPatternToken".to_string(),
        Description: "Time stamp format pattern contains unterminated token in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorUnterminatedTimestampFormatPatternToken, APIError {
        Code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        Description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorInvalidTimestampFormatPatternToken, APIError {
        Code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        Description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorInvalidTimestampFormatPatternSymbol, APIError {
        Code: "EvaluatorInvalidTimestampFormatPatternSymbol".to_string(),
        Description: "Time stamp format pattern contains an invalid symbol in the SQL expression.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrEvaluatorBindingDoesNotExist, APIError {
        Code: "ErrEvaluatorBindingDoesNotExist".to_string(),
        Description: "A column name or a path provided does not exist in the SQL expression".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrMissingHeaders, APIError {
        Code: "MissingHeaders".to_string(),
        Description: "Some headers in the query are missing from the file. Check the file and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidColumnIndex, APIError {
        Code: "InvalidColumnIndex".to_string(),
        Description: "The column index is invalid. Please check the service documentation and try again.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrInvalidDecompressedSize, APIError {
        Code: "XMinioInvalidDecompressedSize".to_string(),
        Description: "The data provided is unfit for decompression".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAddUserInvalidArgument, APIError {
        Code: "XMinioInvalidIAMCredentials".to_string(),
        Description: "Credential is not allowed to be same as admin access key".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrAdminResourceInvalidArgument, APIError {
        Code: "XMinioInvalidResource".to_string(),
        Description: "Policy, user or group names are not allowed to begin or end with space characters".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminAccountNotEligible, APIError {
        Code: "XMinioInvalidIAMCredentials".to_string(),
        Description: "The administrator key is not eligible for this operation".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrAccountNotEligible, APIError {
        Code: "XMinioInvalidIAMCredentials".to_string(),
        Description: "The account key is not eligible for this operation".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrAdminServiceAccountNotFound, APIError {
        Code: "XMinioInvalidIAMCredentials".to_string(),
        Description: "The specified service account is not found".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrPostPolicyConditionInvalidFormat, APIError {
        Code: "PostPolicyInvalidKeyName".to_string(),
        Description: "Invalid according to Policy: Policy Condition failed".to_string(),
        HTTPStatusCode: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    m.insert(ErrInvalidChecksum, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Invalid checksum provided.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLambdaARNInvalid, APIError {
        Code: "LambdaARNInvalid".to_string(),
        Description: "The specified lambda ARN is invalid".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrLambdaARNNotFound, APIError {
        Code: "LambdaARNNotFound".to_string(),
        Description: "The specified lambda ARN does not exist".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrPolicyAlreadyAttached, APIError {
        Code: "XMinioPolicyAlreadyAttached".to_string(),
        Description: "The specified policy is already attached.".to_string(),
        HTTPStatusCode: http_status(StatusCode::CONFLICT),
        ..Default::default()
    });
    m.insert(ErrPolicyNotAttached, APIError {
        Code: "XMinioPolicyNotAttached".to_string(),
        Description: "The specified policy is not found.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    m.insert(ErrInvalidAttributeName, APIError {
        Code: "InvalidArgument".to_string(),
        Description: "Invalid attribute name specified.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminLDAPNotEnabled, APIError {
        Code: "XMinioLDAPNotEnabled".to_string(),
        Description: "LDAP is not enabled. LDAP must be enabled to make LDAP requests.".to_string(),
        HTTPStatusCode: http_status(StatusCode::NOT_IMPLEMENTED),
        ..Default::default()
    });
    m.insert(ErrAdminLDAPExpectedLoginName, APIError {
        Code: "XMinioLDAPExpectedLoginName".to_string(),
        Description: "Expected LDAP short username but was given full DN.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAdminInvalidGroupName, APIError {
        Code: "XMinioInvalidGroupName".to_string(),
        Description: "The group name is invalid.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    m.insert(ErrAddUserValidUTF, APIError {
        Code: "XMinioInvalidUTF".to_string(),
        Description: "Invalid UTF-8 character detected.".to_string(),
        HTTPStatusCode: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errorCodeMap(m)
});

// Code generated by "stringer -type=APIErrorCode -trimprefix=Err api-errors.go"; DO NOT EDIT.

fn _stringer_check() {
	// An "invalid array index" compiler error signifies that the constant values have changed.
	// Re-run the stringer command to generate them again.
	let x: [(); 1];
	const _: () = assert!(ErrNone.0 as i64 == 0);
	const _: () = assert!(ErrAccessDenied.0 as i64 == 1);
	const _: () = assert!(ErrBadDigest.0 as i64 == 2);
	const _: () = assert!(ErrEntityTooSmall.0 as i64 == 3);
	const _: () = assert!(ErrEntityTooLarge.0 as i64 == 4);
	const _: () = assert!(ErrPolicyTooLarge.0 as i64 == 5);
	const _: () = assert!(ErrIncompleteBody.0 as i64 == 6);
	const _: () = assert!(ErrInternalError.0 as i64 == 7);
	const _: () = assert!(ErrInvalidAccessKeyID.0 as i64 == 8);
	const _: () = assert!(ErrAccessKeyDisabled.0 as i64 == 9);
	const _: () = assert!(ErrInvalidArgument.0 as i64 == 10);
	const _: () = assert!(ErrInvalidBucketName.0 as i64 == 11);
	const _: () = assert!(ErrInvalidDigest.0 as i64 == 12);
	const _: () = assert!(ErrInvalidRange.0 as i64 == 13);
	const _: () = assert!(ErrInvalidRangePartNumber.0 as i64 == 14);
	const _: () = assert!(ErrInvalidCopyPartRange.0 as i64 == 15);
	const _: () = assert!(ErrInvalidCopyPartRangeSource.0 as i64 == 16);
	const _: () = assert!(ErrInvalidMaxKeys.0 as i64 == 17);
	const _: () = assert!(ErrInvalidEncodingMethod.0 as i64 == 18);
	const _: () = assert!(ErrInvalidMaxUploads.0 as i64 == 19);
	const _: () = assert!(ErrInvalidMaxParts.0 as i64 == 20);
	const _: () = assert!(ErrInvalidPartNumberMarker.0 as i64 == 21);
	const _: () = assert!(ErrInvalidPartNumber.0 as i64 == 22);
	const _: () = assert!(ErrInvalidRequestBody.0 as i64 == 23);
	const _: () = assert!(ErrInvalidCopySource.0 as i64 == 24);
	const _: () = assert!(ErrInvalidMetadataDirective.0 as i64 == 25);
	const _: () = assert!(ErrInvalidCopyDest.0 as i64 == 26);
	const _: () = assert!(ErrInvalidPolicyDocument.0 as i64 == 27);
	const _: () = assert!(ErrInvalidObjectState.0 as i64 == 28);
	const _: () = assert!(ErrMalformedXML.0 as i64 == 29);
	const _: () = assert!(ErrMissingContentLength.0 as i64 == 30);
	const _: () = assert!(ErrMissingContentMD5.0 as i64 == 31);
	const _: () = assert!(ErrMissingRequestBodyError.0 as i64 == 32);
	const _: () = assert!(ErrMissingSecurityHeader.0 as i64 == 33);
	const _: () = assert!(ErrNoSuchBucket.0 as i64 == 34);
	const _: () = assert!(ErrNoSuchBucketPolicy.0 as i64 == 35);
	const _: () = assert!(ErrNoSuchBucketLifecycle.0 as i64 == 36);
	const _: () = assert!(ErrNoSuchLifecycleConfiguration.0 as i64 == 37);
	const _: () = assert!(ErrInvalidLifecycleWithObjectLock.0 as i64 == 38);
	const _: () = assert!(ErrNoSuchBucketSSEConfig.0 as i64 == 39);
	const _: () = assert!(ErrNoSuchCORSConfiguration.0 as i64 == 40);
	const _: () = assert!(ErrNoSuchWebsiteConfiguration.0 as i64 == 41);
	const _: () = assert!(ErrReplicationConfigurationNotFoundError.0 as i64 == 42);
	const _: () = assert!(ErrRemoteDestinationNotFoundError.0 as i64 == 43);
	const _: () = assert!(ErrReplicationDestinationMissingLock.0 as i64 == 44);
	const _: () = assert!(ErrRemoteTargetNotFoundError.0 as i64 == 45);
	const _: () = assert!(ErrReplicationRemoteConnectionError.0 as i64 == 46);
	const _: () = assert!(ErrReplicationBandwidthLimitError.0 as i64 == 47);
	const _: () = assert!(ErrBucketRemoteIdenticalToSource.0 as i64 == 48);
	const _: () = assert!(ErrBucketRemoteAlreadyExists.0 as i64 == 49);
	const _: () = assert!(ErrBucketRemoteLabelInUse.0 as i64 == 50);
	const _: () = assert!(ErrBucketRemoteArnTypeInvalid.0 as i64 == 51);
	const _: () = assert!(ErrBucketRemoteArnInvalid.0 as i64 == 52);
	const _: () = assert!(ErrBucketRemoteRemoveDisallowed.0 as i64 == 53);
	const _: () = assert!(ErrRemoteTargetNotVersionedError.0 as i64 == 54);
	const _: () = assert!(ErrReplicationSourceNotVersionedError.0 as i64 == 55);
	const _: () = assert!(ErrReplicationNeedsVersioningError.0 as i64 == 56);
	const _: () = assert!(ErrReplicationBucketNeedsVersioningError.0 as i64 == 57);
	const _: () = assert!(ErrReplicationDenyEditError.0 as i64 == 58);
	const _: () = assert!(ErrRemoteTargetDenyAddError.0 as i64 == 59);
	const _: () = assert!(ErrReplicationNoExistingObjects.0 as i64 == 60);
	const _: () = assert!(ErrReplicationValidationError.0 as i64 == 61);
	const _: () = assert!(ErrReplicationPermissionCheckError.0 as i64 == 62);
	const _: () = assert!(ErrObjectRestoreAlreadyInProgress.0 as i64 == 63);
	const _: () = assert!(ErrNoSuchKey.0 as i64 == 64);
	const _: () = assert!(ErrNoSuchUpload.0 as i64 == 65);
	const _: () = assert!(ErrInvalidVersionID.0 as i64 == 66);
	const _: () = assert!(ErrNoSuchVersion.0 as i64 == 67);
	const _: () = assert!(ErrNotImplemented.0 as i64 == 68);
	const _: () = assert!(ErrPreconditionFailed.0 as i64 == 69);
	const _: () = assert!(ErrRequestTimeTooSkewed.0 as i64 == 70);
	const _: () = assert!(ErrSignatureDoesNotMatch.0 as i64 == 71);
	const _: () = assert!(ErrMethodNotAllowed.0 as i64 == 72);
	const _: () = assert!(ErrInvalidPart.0 as i64 == 73);
	const _: () = assert!(ErrInvalidPartOrder.0 as i64 == 74);
	const _: () = assert!(ErrMissingPart.0 as i64 == 75);
	const _: () = assert!(ErrAuthorizationHeaderMalformed.0 as i64 == 76);
	const _: () = assert!(ErrMalformedPOSTRequest.0 as i64 == 77);
	const _: () = assert!(ErrPOSTFileRequired.0 as i64 == 78);
	const _: () = assert!(ErrSignatureVersionNotSupported.0 as i64 == 79);
	const _: () = assert!(ErrBucketNotEmpty.0 as i64 == 80);
	const _: () = assert!(ErrAllAccessDisabled.0 as i64 == 81);
	const _: () = assert!(ErrPolicyInvalidVersion.0 as i64 == 82);
	const _: () = assert!(ErrMissingFields.0 as i64 == 83);
	const _: () = assert!(ErrMissingCredTag.0 as i64 == 84);
	const _: () = assert!(ErrCredMalformed.0 as i64 == 85);
	const _: () = assert!(ErrInvalidRegion.0 as i64 == 86);
	const _: () = assert!(ErrInvalidServiceS3.0 as i64 == 87);
	const _: () = assert!(ErrInvalidServiceSTS.0 as i64 == 88);
	const _: () = assert!(ErrInvalidRequestVersion.0 as i64 == 89);
	const _: () = assert!(ErrMissingSignTag.0 as i64 == 90);
	const _: () = assert!(ErrMissingSignHeadersTag.0 as i64 == 91);
	const _: () = assert!(ErrMalformedDate.0 as i64 == 92);
	const _: () = assert!(ErrMalformedPresignedDate.0 as i64 == 93);
	const _: () = assert!(ErrMalformedCredentialDate.0 as i64 == 94);
	const _: () = assert!(ErrMalformedExpires.0 as i64 == 95);
	const _: () = assert!(ErrNegativeExpires.0 as i64 == 96);
	const _: () = assert!(ErrAuthHeaderEmpty.0 as i64 == 97);
	const _: () = assert!(ErrExpiredPresignRequest.0 as i64 == 98);
	const _: () = assert!(ErrRequestNotReadyYet.0 as i64 == 99);
	const _: () = assert!(ErrUnsignedHeaders.0 as i64 == 100);
	const _: () = assert!(ErrMissingDateHeader.0 as i64 == 101);
	const _: () = assert!(ErrInvalidQuerySignatureAlgo.0 as i64 == 102);
	const _: () = assert!(ErrInvalidQueryParams.0 as i64 == 103);
	const _: () = assert!(ErrBucketAlreadyOwnedByYou.0 as i64 == 104);
	const _: () = assert!(ErrInvalidDuration.0 as i64 == 105);
	const _: () = assert!(ErrBucketAlreadyExists.0 as i64 == 106);
	const _: () = assert!(ErrMetadataTooLarge.0 as i64 == 107);
	const _: () = assert!(ErrUnsupportedMetadata.0 as i64 == 108);
	const _: () = assert!(ErrUnsupportedHostHeader.0 as i64 == 109);
	const _: () = assert!(ErrMaximumExpires.0 as i64 == 110);
	const _: () = assert!(ErrSlowDownRead.0 as i64 == 111);
	const _: () = assert!(ErrSlowDownWrite.0 as i64 == 112);
	const _: () = assert!(ErrMaxVersionsExceeded.0 as i64 == 113);
	const _: () = assert!(ErrInvalidPrefixMarker.0 as i64 == 114);
	const _: () = assert!(ErrBadRequest.0 as i64 == 115);
	const _: () = assert!(ErrKeyTooLongError.0 as i64 == 116);
	const _: () = assert!(ErrInvalidBucketObjectLockConfiguration.0 as i64 == 117);
	const _: () = assert!(ErrObjectLockConfigurationNotFound.0 as i64 == 118);
	const _: () = assert!(ErrObjectLockConfigurationNotAllowed.0 as i64 == 119);
	const _: () = assert!(ErrNoSuchObjectLockConfiguration.0 as i64 == 120);
	const _: () = assert!(ErrObjectLocked.0 as i64 == 121);
	const _: () = assert!(ErrInvalidRetentionDate.0 as i64 == 122);
	const _: () = assert!(ErrPastObjectLockRetainDate.0 as i64 == 123);
	const _: () = assert!(ErrUnknownWORMModeDirective.0 as i64 == 124);
	const _: () = assert!(ErrBucketTaggingNotFound.0 as i64 == 125);
	const _: () = assert!(ErrObjectLockInvalidHeaders.0 as i64 == 126);
	const _: () = assert!(ErrInvalidTagDirective.0 as i64 == 127);
	const _: () = assert!(ErrPolicyAlreadyAttached.0 as i64 == 128);
	const _: () = assert!(ErrPolicyNotAttached.0 as i64 == 129);
	const _: () = assert!(ErrExcessData.0 as i64 == 130);
	const _: () = assert!(ErrPolicyInvalidName.0 as i64 == 131);
	const _: () = assert!(ErrNoTokenRevokeType.0 as i64 == 132);
	const _: () = assert!(ErrAdminOpenIDNotEnabled.0 as i64 == 133);
	const _: () = assert!(ErrAdminNoSuchAccessKey.0 as i64 == 134);
	const _: () = assert!(ErrInvalidEncryptionMethod.0 as i64 == 135);
	const _: () = assert!(ErrInvalidEncryptionKeyID.0 as i64 == 136);
	const _: () = assert!(ErrInsecureSSECustomerRequest.0 as i64 == 137);
	const _: () = assert!(ErrSSEMultipartEncrypted.0 as i64 == 138);
	const _: () = assert!(ErrSSEEncryptedObject.0 as i64 == 139);
	const _: () = assert!(ErrInvalidEncryptionParameters.0 as i64 == 140);
	const _: () = assert!(ErrInvalidEncryptionParametersSSEC.0 as i64 == 141);
	const _: () = assert!(ErrInvalidSSECustomerAlgorithm.0 as i64 == 142);
	const _: () = assert!(ErrInvalidSSECustomerKey.0 as i64 == 143);
	const _: () = assert!(ErrMissingSSECustomerKey.0 as i64 == 144);
	const _: () = assert!(ErrMissingSSECustomerKeyMD5.0 as i64 == 145);
	const _: () = assert!(ErrSSECustomerKeyMD5Mismatch.0 as i64 == 146);
	const _: () = assert!(ErrInvalidSSECustomerParameters.0 as i64 == 147);
	const _: () = assert!(ErrIncompatibleEncryptionMethod.0 as i64 == 148);
	const _: () = assert!(ErrKMSNotConfigured.0 as i64 == 149);
	const _: () = assert!(ErrKMSKeyNotFoundException.0 as i64 == 150);
	const _: () = assert!(ErrKMSDefaultKeyAlreadyConfigured.0 as i64 == 151);
	const _: () = assert!(ErrNoAccessKey.0 as i64 == 152);
	const _: () = assert!(ErrInvalidToken.0 as i64 == 153);
	const _: () = assert!(ErrEventNotification.0 as i64 == 154);
	const _: () = assert!(ErrARNNotification.0 as i64 == 155);
	const _: () = assert!(ErrRegionNotification.0 as i64 == 156);
	const _: () = assert!(ErrOverlappingFilterNotification.0 as i64 == 157);
	const _: () = assert!(ErrFilterNameInvalid.0 as i64 == 158);
	const _: () = assert!(ErrFilterNamePrefix.0 as i64 == 159);
	const _: () = assert!(ErrFilterNameSuffix.0 as i64 == 160);
	const _: () = assert!(ErrFilterValueInvalid.0 as i64 == 161);
	const _: () = assert!(ErrOverlappingConfigs.0 as i64 == 162);
	const _: () = assert!(ErrUnsupportedNotification.0 as i64 == 163);
	const _: () = assert!(ErrContentSHA256Mismatch.0 as i64 == 164);
	const _: () = assert!(ErrContentChecksumMismatch.0 as i64 == 165);
	const _: () = assert!(ErrStorageFull.0 as i64 == 166);
	const _: () = assert!(ErrRequestBodyParse.0 as i64 == 167);
	const _: () = assert!(ErrObjectExistsAsDirectory.0 as i64 == 168);
	const _: () = assert!(ErrInvalidObjectName.0 as i64 == 169);
	const _: () = assert!(ErrInvalidObjectNamePrefixSlash.0 as i64 == 170);
	const _: () = assert!(ErrInvalidResourceName.0 as i64 == 171);
	const _: () = assert!(ErrInvalidLifecycleQueryParameter.0 as i64 == 172);
	const _: () = assert!(ErrServerNotInitialized.0 as i64 == 173);
	const _: () = assert!(ErrBucketMetadataNotInitialized.0 as i64 == 174);
	const _: () = assert!(ErrRequestTimedout.0 as i64 == 175);
	const _: () = assert!(ErrClientDisconnected.0 as i64 == 176);
	const _: () = assert!(ErrTooManyRequests.0 as i64 == 177);
	const _: () = assert!(ErrInvalidRequest.0 as i64 == 178);
	const _: () = assert!(ErrTransitionStorageClassNotFoundError.0 as i64 == 179);
	const _: () = assert!(ErrInvalidStorageClass.0 as i64 == 180);
	const _: () = assert!(ErrBackendDown.0 as i64 == 181);
	const _: () = assert!(ErrMalformedJSON.0 as i64 == 182);
	const _: () = assert!(ErrAdminNoSuchUser.0 as i64 == 183);
	const _: () = assert!(ErrAdminNoSuchUserLDAPWarn.0 as i64 == 184);
	const _: () = assert!(ErrAdminLDAPExpectedLoginName.0 as i64 == 185);
	const _: () = assert!(ErrAdminNoSuchGroup.0 as i64 == 186);
	const _: () = assert!(ErrAdminGroupNotEmpty.0 as i64 == 187);
	const _: () = assert!(ErrAdminGroupDisabled.0 as i64 == 188);
	const _: () = assert!(ErrAdminInvalidGroupName.0 as i64 == 189);
	const _: () = assert!(ErrAdminNoSuchJob.0 as i64 == 190);
	const _: () = assert!(ErrAdminNoSuchPolicy.0 as i64 == 191);
	const _: () = assert!(ErrAdminPolicyChangeAlreadyApplied.0 as i64 == 192);
	const _: () = assert!(ErrAdminInvalidArgument.0 as i64 == 193);
	const _: () = assert!(ErrAdminInvalidAccessKey.0 as i64 == 194);
	const _: () = assert!(ErrAdminInvalidSecretKey.0 as i64 == 195);
	const _: () = assert!(ErrAdminConfigNoQuorum.0 as i64 == 196);
	const _: () = assert!(ErrAdminConfigTooLarge.0 as i64 == 197);
	const _: () = assert!(ErrAdminConfigBadJSON.0 as i64 == 198);
	const _: () = assert!(ErrAdminNoSuchConfigTarget.0 as i64 == 199);
	const _: () = assert!(ErrAdminConfigEnvOverridden.0 as i64 == 200);
	const _: () = assert!(ErrAdminConfigDuplicateKeys.0 as i64 == 201);
	const _: () = assert!(ErrAdminConfigInvalidIDPType.0 as i64 == 202);
	const _: () = assert!(ErrAdminConfigLDAPNonDefaultConfigName.0 as i64 == 203);
	const _: () = assert!(ErrAdminConfigLDAPValidation.0 as i64 == 204);
	const _: () = assert!(ErrAdminConfigIDPCfgNameAlreadyExists.0 as i64 == 205);
	const _: () = assert!(ErrAdminConfigIDPCfgNameDoesNotExist.0 as i64 == 206);
	const _: () = assert!(ErrInsecureClientRequest.0 as i64 == 207);
	const _: () = assert!(ErrObjectTampered.0 as i64 == 208);
	const _: () = assert!(ErrAdminLDAPNotEnabled.0 as i64 == 209);
	const _: () = assert!(ErrSiteReplicationInvalidRequest.0 as i64 == 210);
	const _: () = assert!(ErrSiteReplicationPeerResp.0 as i64 == 211);
	const _: () = assert!(ErrSiteReplicationBackendIssue.0 as i64 == 212);
	const _: () = assert!(ErrSiteReplicationServiceAccountError.0 as i64 == 213);
	const _: () = assert!(ErrSiteReplicationBucketConfigError.0 as i64 == 214);
	const _: () = assert!(ErrSiteReplicationBucketMetaError.0 as i64 == 215);
	const _: () = assert!(ErrSiteReplicationIAMError.0 as i64 == 216);
	const _: () = assert!(ErrSiteReplicationConfigMissing.0 as i64 == 217);
	const _: () = assert!(ErrSiteReplicationIAMConfigMismatch.0 as i64 == 218);
	const _: () = assert!(ErrAdminRebalanceAlreadyStarted.0 as i64 == 219);
	const _: () = assert!(ErrAdminRebalanceNotStarted.0 as i64 == 220);
	const _: () = assert!(ErrAdminBucketQuotaExceeded.0 as i64 == 221);
	const _: () = assert!(ErrAdminNoSuchQuotaConfiguration.0 as i64 == 222);
	const _: () = assert!(ErrHealNotImplemented.0 as i64 == 223);
	const _: () = assert!(ErrHealNoSuchProcess.0 as i64 == 224);
	const _: () = assert!(ErrHealInvalidClientToken.0 as i64 == 225);
	const _: () = assert!(ErrHealMissingBucket.0 as i64 == 226);
	const _: () = assert!(ErrHealAlreadyRunning.0 as i64 == 227);
	const _: () = assert!(ErrHealOverlappingPaths.0 as i64 == 228);
	const _: () = assert!(ErrIncorrectContinuationToken.0 as i64 == 229);
	const _: () = assert!(ErrEmptyRequestBody.0 as i64 == 230);
	const _: () = assert!(ErrUnsupportedFunction.0 as i64 == 231);
	const _: () = assert!(ErrInvalidExpressionType.0 as i64 == 232);
	const _: () = assert!(ErrBusy.0 as i64 == 233);
	const _: () = assert!(ErrUnauthorizedAccess.0 as i64 == 234);
	const _: () = assert!(ErrExpressionTooLong.0 as i64 == 235);
	const _: () = assert!(ErrIllegalSQLFunctionArgument.0 as i64 == 236);
	const _: () = assert!(ErrInvalidKeyPath.0 as i64 == 237);
	const _: () = assert!(ErrInvalidCompressionFormat.0 as i64 == 238);
	const _: () = assert!(ErrInvalidFileHeaderInfo.0 as i64 == 239);
	const _: () = assert!(ErrInvalidJSONType.0 as i64 == 240);
	const _: () = assert!(ErrInvalidQuoteFields.0 as i64 == 241);
	const _: () = assert!(ErrInvalidRequestParameter.0 as i64 == 242);
	const _: () = assert!(ErrInvalidDataType.0 as i64 == 243);
	const _: () = assert!(ErrInvalidTextEncoding.0 as i64 == 244);
	const _: () = assert!(ErrInvalidDataSource.0 as i64 == 245);
	const _: () = assert!(ErrInvalidTableAlias.0 as i64 == 246);
	const _: () = assert!(ErrMissingRequiredParameter.0 as i64 == 247);
	const _: () = assert!(ErrObjectSerializationConflict.0 as i64 == 248);
	const _: () = assert!(ErrUnsupportedSQLOperation.0 as i64 == 249);
	const _: () = assert!(ErrUnsupportedSQLStructure.0 as i64 == 250);
	const _: () = assert!(ErrUnsupportedSyntax.0 as i64 == 251);
	const _: () = assert!(ErrUnsupportedRangeHeader.0 as i64 == 252);
	const _: () = assert!(ErrLexerInvalidChar.0 as i64 == 253);
	const _: () = assert!(ErrLexerInvalidOperator.0 as i64 == 254);
	const _: () = assert!(ErrLexerInvalidLiteral.0 as i64 == 255);
	const _: () = assert!(ErrLexerInvalidIONLiteral.0 as i64 == 256);
	const _: () = assert!(ErrParseExpectedDatePart.0 as i64 == 257);
	const _: () = assert!(ErrParseExpectedKeyword.0 as i64 == 258);
	const _: () = assert!(ErrParseExpectedTokenType.0 as i64 == 259);
	const _: () = assert!(ErrParseExpected2TokenTypes.0 as i64 == 260);
	const _: () = assert!(ErrParseExpectedNumber.0 as i64 == 261);
	const _: () = assert!(ErrParseExpectedRightParenBuiltinFunctionCall.0 as i64 == 262);
	const _: () = assert!(ErrParseExpectedTypeName.0 as i64 == 263);
	const _: () = assert!(ErrParseExpectedWhenClause.0 as i64 == 264);
	const _: () = assert!(ErrParseUnsupportedToken.0 as i64 == 265);
	const _: () = assert!(ErrParseUnsupportedLiteralsGroupBy.0 as i64 == 266);
	const _: () = assert!(ErrParseExpectedMember.0 as i64 == 267);
	const _: () = assert!(ErrParseUnsupportedSelect.0 as i64 == 268);
	const _: () = assert!(ErrParseUnsupportedCase.0 as i64 == 269);
	const _: () = assert!(ErrParseUnsupportedCaseClause.0 as i64 == 270);
	const _: () = assert!(ErrParseUnsupportedAlias.0 as i64 == 271);
	const _: () = assert!(ErrParseUnsupportedSyntax.0 as i64 == 272);
	const _: () = assert!(ErrParseUnknownOperator.0 as i64 == 273);
	const _: () = assert!(ErrParseMissingIdentAfterAt.0 as i64 == 274);
	const _: () = assert!(ErrParseUnexpectedOperator.0 as i64 == 275);
	const _: () = assert!(ErrParseUnexpectedTerm.0 as i64 == 276);
	const _: () = assert!(ErrParseUnexpectedToken.0 as i64 == 277);
	const _: () = assert!(ErrParseUnexpectedKeyword.0 as i64 == 278);
	const _: () = assert!(ErrParseExpectedExpression.0 as i64 == 279);
	const _: () = assert!(ErrParseExpectedLeftParenAfterCast.0 as i64 == 280);
	const _: () = assert!(ErrParseExpectedLeftParenValueConstructor.0 as i64 == 281);
	const _: () = assert!(ErrParseExpectedLeftParenBuiltinFunctionCall.0 as i64 == 282);
	const _: () = assert!(ErrParseExpectedArgumentDelimiter.0 as i64 == 283);
	const _: () = assert!(ErrParseCastArity.0 as i64 == 284);
	const _: () = assert!(ErrParseInvalidTypeParam.0 as i64 == 285);
	const _: () = assert!(ErrParseEmptySelect.0 as i64 == 286);
	const _: () = assert!(ErrParseSelectMissingFrom.0 as i64 == 287);
	const _: () = assert!(ErrParseExpectedIdentForGroupName.0 as i64 == 288);
	const _: () = assert!(ErrParseExpectedIdentForAlias.0 as i64 == 289);
	const _: () = assert!(ErrParseUnsupportedCallWithStar.0 as i64 == 290);
	const _: () = assert!(ErrParseNonUnaryAggregateFunctionCall.0 as i64 == 291);
	const _: () = assert!(ErrParseMalformedJoin.0 as i64 == 292);
	const _: () = assert!(ErrParseExpectedIdentForAt.0 as i64 == 293);
	const _: () = assert!(ErrParseAsteriskIsNotAloneInSelectList.0 as i64 == 294);
	const _: () = assert!(ErrParseCannotMixSqbAndWildcardInSelectList.0 as i64 == 295);
	const _: () = assert!(ErrParseInvalidContextForWildcardInSelectList.0 as i64 == 296);
	const _: () = assert!(ErrIncorrectSQLFunctionArgumentType.0 as i64 == 297);
	const _: () = assert!(ErrValueParseFailure.0 as i64 == 298);
	const _: () = assert!(ErrEvaluatorInvalidArguments.0 as i64 == 299);
	const _: () = assert!(ErrIntegerOverflow.0 as i64 == 300);
	const _: () = assert!(ErrLikeInvalidInputs.0 as i64 == 301);
	const _: () = assert!(ErrCastFailed.0 as i64 == 302);
	const _: () = assert!(ErrInvalidCast.0 as i64 == 303);
	const _: () = assert!(ErrEvaluatorInvalidTimestampFormatPattern.0 as i64 == 304);
	const _: () = assert!(ErrEvaluatorInvalidTimestampFormatPatternSymbolForParsing.0 as i64 == 305);
	const _: () = assert!(ErrEvaluatorTimestampFormatPatternDuplicateFields.0 as i64 == 306);
	const _: () = assert!(ErrEvaluatorTimestampFormatPatternHourClockAmPmMismatch.0 as i64 == 307);
	const _: () = assert!(ErrEvaluatorUnterminatedTimestampFormatPatternToken.0 as i64 == 308);
	const _: () = assert!(ErrEvaluatorInvalidTimestampFormatPatternToken.0 as i64 == 309);
	const _: () = assert!(ErrEvaluatorInvalidTimestampFormatPatternSymbol.0 as i64 == 310);
	const _: () = assert!(ErrEvaluatorBindingDoesNotExist.0 as i64 == 311);
	const _: () = assert!(ErrMissingHeaders.0 as i64 == 312);
	const _: () = assert!(ErrInvalidColumnIndex.0 as i64 == 313);
	const _: () = assert!(ErrAdminConfigNotificationTargetsFailed.0 as i64 == 314);
	const _: () = assert!(ErrAdminProfilerNotEnabled.0 as i64 == 315);
	const _: () = assert!(ErrInvalidDecompressedSize.0 as i64 == 316);
	const _: () = assert!(ErrAddUserInvalidArgument.0 as i64 == 317);
	const _: () = assert!(ErrAddUserValidUTF.0 as i64 == 318);
	const _: () = assert!(ErrAdminResourceInvalidArgument.0 as i64 == 319);
	const _: () = assert!(ErrAdminAccountNotEligible.0 as i64 == 320);
	const _: () = assert!(ErrAccountNotEligible.0 as i64 == 321);
	const _: () = assert!(ErrAdminServiceAccountNotFound.0 as i64 == 322);
	const _: () = assert!(ErrPostPolicyConditionInvalidFormat.0 as i64 == 323);
	const _: () = assert!(ErrInvalidChecksum.0 as i64 == 324);
	const _: () = assert!(ErrLambdaARNInvalid.0 as i64 == 325);
	const _: () = assert!(ErrLambdaARNNotFound.0 as i64 == 326);
	const _: () = assert!(ErrInvalidAttributeName.0 as i64 == 327);
	const _: () = assert!(ErrAdminNoAccessKey.0 as i64 == 328);
	const _: () = assert!(ErrAdminNoSecretKey.0 as i64 == 329);
	const _: () = assert!(ErrIAMNotInitialized.0 as i64 == 330);
	const _: () = assert!(ErrMultipartListingLegacy.0 as i64 == 331);
	const _: () = assert!(ErrMultipartListingIdentity.0 as i64 == 332);
	const _: () = assert!(ErrSlowDown.0 as i64 == 333);
	const _: () = assert!(apiErrCodeEnd.0 as i64 == 334);
}

const _APIErrorCode_name: &str = "NoneAccessDeniedBadDigestEntityTooSmallEntityTooLargePolicyTooLargeIncompleteBodyInternalErrorInvalidAccessKeyIDAccessKeyDisabledInvalidArgumentInvalidBucketNameInvalidDigestInvalidRangeInvalidRangePartNumberInvalidCopyPartRangeInvalidCopyPartRangeSourceInvalidMaxKeysInvalidEncodingMethodInvalidMaxUploadsInvalidMaxPartsInvalidPartNumberMarkerInvalidPartNumberInvalidRequestBodyInvalidCopySourceInvalidMetadataDirectiveInvalidCopyDestInvalidPolicyDocumentInvalidObjectStateMalformedXMLMissingContentLengthMissingContentMD5MissingRequestBodyErrorMissingSecurityHeaderNoSuchBucketNoSuchBucketPolicyNoSuchBucketLifecycleNoSuchLifecycleConfigurationInvalidLifecycleWithObjectLockNoSuchBucketSSEConfigNoSuchCORSConfigurationNoSuchWebsiteConfigurationReplicationConfigurationNotFoundErrorRemoteDestinationNotFoundErrorReplicationDestinationMissingLockRemoteTargetNotFoundErrorReplicationRemoteConnectionErrorReplicationBandwidthLimitErrorBucketRemoteIdenticalToSourceBucketRemoteAlreadyExistsBucketRemoteLabelInUseBucketRemoteArnTypeInvalidBucketRemoteArnInvalidBucketRemoteRemoveDisallowedRemoteTargetNotVersionedErrorReplicationSourceNotVersionedErrorReplicationNeedsVersioningErrorReplicationBucketNeedsVersioningErrorReplicationDenyEditErrorRemoteTargetDenyAddErrorReplicationNoExistingObjectsReplicationValidationErrorReplicationPermissionCheckErrorObjectRestoreAlreadyInProgressNoSuchKeyNoSuchUploadInvalidVersionIDNoSuchVersionNotImplementedPreconditionFailedRequestTimeTooSkewedSignatureDoesNotMatchMethodNotAllowedInvalidPartInvalidPartOrderMissingPartAuthorizationHeaderMalformedMalformedPOSTRequestPOSTFileRequiredSignatureVersionNotSupportedBucketNotEmptyAllAccessDisabledPolicyInvalidVersionMissingFieldsMissingCredTagCredMalformedInvalidRegionInvalidServiceS3InvalidServiceSTSInvalidRequestVersionMissingSignTagMissingSignHeadersTagMalformedDateMalformedPresignedDateMalformedCredentialDateMalformedExpiresNegativeExpiresAuthHeaderEmptyExpiredPresignRequestRequestNotReadyYetUnsignedHeadersMissingDateHeaderInvalidQuerySignatureAlgoInvalidQueryParamsBucketAlreadyOwnedByYouInvalidDurationBucketAlreadyExistsMetadataTooLargeUnsupportedMetadataUnsupportedHostHeaderMaximumExpiresSlowDownReadSlowDownWriteMaxVersionsExceededInvalidPrefixMarkerBadRequestKeyTooLongErrorInvalidBucketObjectLockConfigurationObjectLockConfigurationNotFoundObjectLockConfigurationNotAllowedNoSuchObjectLockConfigurationObjectLockedInvalidRetentionDatePastObjectLockRetainDateUnknownWORMModeDirectiveBucketTaggingNotFoundObjectLockInvalidHeadersInvalidTagDirectivePolicyAlreadyAttachedPolicyNotAttachedExcessDataPolicyInvalidNameNoTokenRevokeTypeAdminOpenIDNotEnabledAdminNoSuchAccessKeyInvalidEncryptionMethodInvalidEncryptionKeyIDInsecureSSECustomerRequestSSEMultipartEncryptedSSEEncryptedObjectInvalidEncryptionParametersInvalidEncryptionParametersSSECInvalidSSECustomerAlgorithmInvalidSSECustomerKeyMissingSSECustomerKeyMissingSSECustomerKeyMD5SSECustomerKeyMD5MismatchInvalidSSECustomerParametersIncompatibleEncryptionMethodKMSNotConfiguredKMSKeyNotFoundExceptionKMSDefaultKeyAlreadyConfiguredNoAccessKeyInvalidTokenEventNotificationARNNotificationRegionNotificationOverlappingFilterNotificationFilterNameInvalidFilterNamePrefixFilterNameSuffixFilterValueInvalidOverlappingConfigsUnsupportedNotificationContentSHA256MismatchContentChecksumMismatchStorageFullRequestBodyParseObjectExistsAsDirectoryInvalidObjectNameInvalidObjectNamePrefixSlashInvalidResourceNameInvalidLifecycleQueryParameterServerNotInitializedBucketMetadataNotInitializedRequestTimedoutClientDisconnectedTooManyRequestsInvalidRequestTransitionStorageClassNotFoundErrorInvalidStorageClassBackendDownMalformedJSONAdminNoSuchUserAdminNoSuchUserLDAPWarnAdminLDAPExpectedLoginNameAdminNoSuchGroupAdminGroupNotEmptyAdminGroupDisabledAdminInvalidGroupNameAdminNoSuchJobAdminNoSuchPolicyAdminPolicyChangeAlreadyAppliedAdminInvalidArgumentAdminInvalidAccessKeyAdminInvalidSecretKeyAdminConfigNoQuorumAdminConfigTooLargeAdminConfigBadJSONAdminNoSuchConfigTargetAdminConfigEnvOverriddenAdminConfigDuplicateKeysAdminConfigInvalidIDPTypeAdminConfigLDAPNonDefaultConfigNameAdminConfigLDAPValidationAdminConfigIDPCfgNameAlreadyExistsAdminConfigIDPCfgNameDoesNotExistInsecureClientRequestObjectTamperedAdminLDAPNotEnabledSiteReplicationInvalidRequestSiteReplicationPeerRespSiteReplicationBackendIssueSiteReplicationServiceAccountErrorSiteReplicationBucketConfigErrorSiteReplicationBucketMetaErrorSiteReplicationIAMErrorSiteReplicationConfigMissingSiteReplicationIAMConfigMismatchAdminRebalanceAlreadyStartedAdminRebalanceNotStartedAdminBucketQuotaExceededAdminNoSuchQuotaConfigurationHealNotImplementedHealNoSuchProcessHealInvalidClientTokenHealMissingBucketHealAlreadyRunningHealOverlappingPathsIncorrectContinuationTokenEmptyRequestBodyUnsupportedFunctionInvalidExpressionTypeBusyUnauthorizedAccessExpressionTooLongIllegalSQLFunctionArgumentInvalidKeyPathInvalidCompressionFormatInvalidFileHeaderInfoInvalidJSONTypeInvalidQuoteFieldsInvalidRequestParameterInvalidDataTypeInvalidTextEncodingInvalidDataSourceInvalidTableAliasMissingRequiredParameterObjectSerializationConflictUnsupportedSQLOperationUnsupportedSQLStructureUnsupportedSyntaxUnsupportedRangeHeaderLexerInvalidCharLexerInvalidOperatorLexerInvalidLiteralLexerInvalidIONLiteralParseExpectedDatePartParseExpectedKeywordParseExpectedTokenTypeParseExpected2TokenTypesParseExpectedNumberParseExpectedRightParenBuiltinFunctionCallParseExpectedTypeNameParseExpectedWhenClauseParseUnsupportedTokenParseUnsupportedLiteralsGroupByParseExpectedMemberParseUnsupportedSelectParseUnsupportedCaseParseUnsupportedCaseClauseParseUnsupportedAliasParseUnsupportedSyntaxParseUnknownOperatorParseMissingIdentAfterAtParseUnexpectedOperatorParseUnexpectedTermParseUnexpectedTokenParseUnexpectedKeywordParseExpectedExpressionParseExpectedLeftParenAfterCastParseExpectedLeftParenValueConstructorParseExpectedLeftParenBuiltinFunctionCallParseExpectedArgumentDelimiterParseCastArityParseInvalidTypeParamParseEmptySelectParseSelectMissingFromParseExpectedIdentForGroupNameParseExpectedIdentForAliasParseUnsupportedCallWithStarParseNonUnaryAggregateFunctionCallParseMalformedJoinParseExpectedIdentForAtParseAsteriskIsNotAloneInSelectListParseCannotMixSqbAndWildcardInSelectListParseInvalidContextForWildcardInSelectListIncorrectSQLFunctionArgumentTypeValueParseFailureEvaluatorInvalidArgumentsIntegerOverflowLikeInvalidInputsCastFailedInvalidCastEvaluatorInvalidTimestampFormatPatternEvaluatorInvalidTimestampFormatPatternSymbolForParsingEvaluatorTimestampFormatPatternDuplicateFieldsEvaluatorTimestampFormatPatternHourClockAmPmMismatchEvaluatorUnterminatedTimestampFormatPatternTokenEvaluatorInvalidTimestampFormatPatternTokenEvaluatorInvalidTimestampFormatPatternSymbolEvaluatorBindingDoesNotExistMissingHeadersInvalidColumnIndexAdminConfigNotificationTargetsFailedAdminProfilerNotEnabledInvalidDecompressedSizeAddUserInvalidArgumentAddUserValidUTFAdminResourceInvalidArgumentAdminAccountNotEligibleAccountNotEligibleAdminServiceAccountNotFoundPostPolicyConditionInvalidFormatInvalidChecksumLambdaARNInvalidLambdaARNNotFoundInvalidAttributeNameAdminNoAccessKeyAdminNoSecretKeyIAMNotInitializedMultipartListingLegacyMultipartListingIdentitySlowDownapiErrCodeEnd";

static _APIErrorCode_index: [u16; 336] = [0, 4, 16, 25, 39, 53, 67, 81, 94, 112, 129, 144, 161, 174, 186, 208, 228, 254, 268, 289, 306, 321, 344, 361, 379, 396, 420, 435, 456, 474, 486, 506, 523, 546, 567, 579, 597, 618, 646, 676, 697, 720, 746, 783, 813, 846, 871, 903, 933, 962, 987, 1009, 1035, 1057, 1085, 1114, 1148, 1179, 1216, 1240, 1264, 1292, 1318, 1349, 1379, 1388, 1400, 1416, 1429, 1443, 1461, 1481, 1502, 1518, 1529, 1545, 1556, 1584, 1604, 1620, 1648, 1662, 1679, 1699, 1712, 1726, 1739, 1752, 1768, 1785, 1806, 1820, 1841, 1854, 1876, 1899, 1915, 1930, 1945, 1966, 1984, 1999, 2016, 2041, 2059, 2082, 2097, 2116, 2132, 2151, 2172, 2186, 2198, 2211, 2230, 2249, 2259, 2274, 2310, 2341, 2374, 2403, 2415, 2435, 2459, 2483, 2504, 2528, 2547, 2568, 2585, 2595, 2612, 2629, 2650, 2670, 2693, 2715, 2741, 2762, 2780, 2807, 2838, 2865, 2886, 2907, 2931, 2956, 2984, 3012, 3028, 3051, 3081, 3092, 3104, 3121, 3136, 3154, 3183, 3200, 3216, 3232, 3250, 3268, 3291, 3312, 3335, 3346, 3362, 3385, 3402, 3430, 3449, 3479, 3499, 3527, 3542, 3560, 3575, 3589, 3624, 3643, 3654, 3667, 3682, 3705, 3731, 3747, 3765, 3783, 3804, 3818, 3835, 3866, 3886, 3907, 3928, 3947, 3966, 3984, 4007, 4031, 4055, 4080, 4115, 4140, 4174, 4207, 4228, 4242, 4261, 4290, 4313, 4340, 4374, 4406, 4436, 4459, 4487, 4519, 4547, 4571, 4595, 4624, 4642, 4659, 4681, 4698, 4716, 4736, 4762, 4778, 4797, 4818, 4822, 4840, 4857, 4883, 4897, 4921, 4942, 4957, 4975, 4998, 5013, 5032, 5049, 5066, 5090, 5117, 5140, 5163, 5180, 5202, 5218, 5238, 5257, 5279, 5300, 5320, 5342, 5366, 5385, 5427, 5448, 5471, 5492, 5523, 5542, 5564, 5584, 5610, 5631, 5653, 5673, 5697, 5720, 5739, 5759, 5781, 5804, 5835, 5873, 5914, 5944, 5958, 5979, 5995, 6017, 6047, 6073, 6101, 6135, 6153, 6176, 6211, 6251, 6293, 6325, 6342, 6367, 6382, 6399, 6409, 6420, 6458, 6512, 6558, 6610, 6658, 6701, 6745, 6773, 6787, 6805, 6841, 6864, 6887, 6909, 6924, 6952, 6975, 6993, 7020, 7052, 7067, 7083, 7100, 7120, 7136, 7152, 7169, 7191, 7215, 7223, 7236];

impl APIErrorCode {
	pub fn String(&self) -> String {
		let i = self.0 as i64;
		let idx = (i - 0) as i64;
		if i < 0 || idx >= (_APIErrorCode_index.len() as i64) - 1 {
			return "APIErrorCode(".to_string() + &i.to_string() + ")";
		}
		_APIErrorCode_name[_APIErrorCode_index[idx as usize] as usize.._APIErrorCode_index[idx as usize + 1] as usize].to_string()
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
