//! The S3 error code of every error the layers below report: one row per entry of the sentinel and typed tables, the order
//! of the tables, the time-out and cancellation rules and the answers an `InternalError` is interpreted into.
use s3lite_ctx::Ctx;
use anyhow::{Error, anyhow};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_service_core::cmd::{BucketMetadataError, EncryptionError, to_api_error_code};
use s3lite_service_core::cmd::batch_types::BatchError;
use s3lite_service_core::cmd::pools_types::{LifecycleError, MultipartListingError};
use s3lite_types::cmd::{
    BackendDown, InsufficientReadQuorum, InvalidPart, InvalidUploadID,
    InvalidUploadIDKeyCombination, MalformedUploadID, MultipartChecksumError, NotImplemented,
    OperationTimedOut, PartTooBig, PartTooSmall, PreConditionFailed, RemoteTargetConnectionErr,
    SignatureDoesNotMatch, SlowDown, StorageFull, UnsupportedMetadata,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::domain::types::typed_errors::{IamError, PeerError, RequestError};
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_ACCESS_DENIED, ERR_ADMIN_BUCKET_QUOTA_EXCEEDED, ERR_ADMIN_GROUP_NOT_EMPTY,
    ERR_ADMIN_INVALID_ACCESS_KEY, ERR_ADMIN_INVALID_ARGUMENT, ERR_ADMIN_INVALID_GROUP_NAME,
    ERR_ADMIN_INVALID_SECRET_KEY, ERR_ADMIN_NO_ACCESS_KEY, ERR_ADMIN_NO_SECRET_KEY,
    ERR_ADMIN_NO_SUCH_ACCESS_KEY, ERR_ADMIN_NO_SUCH_GROUP, ERR_ADMIN_NO_SUCH_JOB,
    ERR_ADMIN_NO_SUCH_POLICY, ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION, ERR_ADMIN_NO_SUCH_USER,
    ERR_ADMIN_NO_SUCH_USER_LDAP_WARN, ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED,
    ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND, ERR_ALL_ACCESS_DISABLED, ERR_ARN_NOTIFICATION,
    ERR_BACKEND_DOWN, ERR_BAD_DIGEST, ERR_BUCKET_ALREADY_EXISTS, ERR_BUCKET_ALREADY_OWNED_BY_YOU,
    ERR_BUCKET_METADATA_NOT_INITIALIZED, ERR_BUCKET_NOT_EMPTY, ERR_BUCKET_REMOTE_ALREADY_EXISTS,
    ERR_BUCKET_REMOTE_ARN_INVALID, ERR_BUCKET_REMOTE_ARN_TYPE_INVALID,
    ERR_BUCKET_REMOTE_LABEL_IN_USE, ERR_BUCKET_REMOTE_REMOVE_DISALLOWED,
    ERR_BUCKET_TAGGING_NOT_FOUND, ERR_CLIENT_DISCONNECTED, ERR_CONTENT_CHECKSUM_MISMATCH,
    ERR_CONTENT_SHA256_MISMATCH, ERR_ENTITY_TOO_LARGE, ERR_ENTITY_TOO_SMALL,
    ERR_EVENT_NOTIFICATION, ERR_EXCESS_DATA, ERR_FILTER_NAME_INVALID, ERR_FILTER_NAME_PREFIX,
    ERR_FILTER_NAME_SUFFIX, ERR_FILTER_VALUE_INVALID, ERR_INCOMPATIBLE_ENCRYPTION_METHOD,
    ERR_INCOMPLETE_BODY, ERR_INTERNAL_ERROR, ERR_INVALID_BUCKET_NAME, ERR_INVALID_CHECKSUM,
    ERR_INVALID_DECOMPRESSED_SIZE, ERR_INVALID_ENCRYPTION_KEY_ID, ERR_INVALID_ENCRYPTION_METHOD,
    ERR_INVALID_ENCRYPTION_PARAMETERS, ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC,
    ERR_INVALID_MAX_PARTS, ERR_INVALID_OBJECT_NAME, ERR_INVALID_OBJECT_NAME_PREFIX_SLASH,
    ERR_INVALID_OBJECT_STATE, ERR_INVALID_PART, ERR_INVALID_RANGE, ERR_INVALID_REQUEST,
    ERR_INVALID_RETENTION_DATE, ERR_INVALID_SSE_CUSTOMER_ALGORITHM,
    ERR_INVALID_SSE_CUSTOMER_PARAMETERS, ERR_INVALID_STORAGE_CLASS, ERR_INVALID_VERSION_ID,
    ERR_KEY_TOO_LONG_ERROR, ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED,
    ERR_KMS_KEY_NOT_FOUND_EXCEPTION, ERR_KMS_NOT_CONFIGURED, ERR_MALFORMED_XML,
    ERR_MAX_VERSIONS_EXCEEDED, ERR_METHOD_NOT_ALLOWED, ERR_MISSING_SSE_CUSTOMER_KEY,
    ERR_MISSING_SSE_CUSTOMER_KEY_MD5, ERR_MULTIPART_LISTING_IDENTITY, ERR_NOT_IMPLEMENTED,
    ERR_NO_SUCH_BUCKET, ERR_NO_SUCH_BUCKET_POLICY, ERR_NO_SUCH_BUCKET_SSE_CONFIG, ERR_NO_SUCH_KEY,
    ERR_NO_SUCH_LIFECYCLE_CONFIGURATION, ERR_NO_SUCH_UPLOAD, ERR_NO_SUCH_VERSION,
    ERR_OBJECT_EXISTS_AS_DIRECTORY, ERR_OBJECT_LOCKED, ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND,
    ERR_OBJECT_LOCK_INVALID_HEADERS, ERR_OBJECT_TAMPERED, ERR_OVERLAPPING_CONFIGS,
    ERR_OVERLAPPING_FILTER_NOTIFICATION, ERR_PAST_OBJECT_LOCK_RETAIN_DATE, ERR_PRECONDITION_FAILED,
    ERR_REGION_NOTIFICATION, ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR,
    ERR_REMOTE_TARGET_NOT_FOUND_ERROR, ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR,
    ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
    ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR, ERR_REQUEST_TIMEDOUT, ERR_SERVER_NOT_INITIALIZED,
    ERR_SIGNATURE_DOES_NOT_MATCH, ERR_SLOW_DOWN, ERR_SLOW_DOWN_READ, ERR_SLOW_DOWN_WRITE,
    ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH, ERR_SSE_ENCRYPTED_OBJECT, ERR_STORAGE_FULL,
    ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR, ERR_UNKNOWN_WORM_MODE_DIRECTIVE,
    ERR_UNSUPPORTED_METADATA, ERR_UNSUPPORTED_NOTIFICATION, TamperError,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::auth;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::crypto;
use s3lite_services::internal::event;
use s3lite_services::internal::hash;
use s3lite_services::internal::ioutil;

fn error_of<Source: std::error::Error + Send + Sync + 'static>(source: Source) -> Error {
    Error::new(source)
}

macro_rules! sentinel_rows {
    ($($sentinel:expr => $code:expr),* $(,)?) => {
        vec![$((error_of($sentinel), $code, stringify!($sentinel))),*]
    };
}

macro_rules! typed_rows {
    ($($typed:expr => $code:expr),* $(,)?) => {
        vec![$((error_of($typed), $code, stringify!($typed))),*]
    };
}

/// Asserts that every error of the table maps to its S3 error code.
fn assert_codes(rows: Vec<(Error, APIErrorCode, &str)>) {
    let ctx = Ctx::background();
    for (error, expected, name) in rows {
        assert_eq!(to_api_error_code(&ctx, &error), expected, "{name}");
    }
}

#[test]
fn the_sentinel_errors_of_requests_iam_and_credentials_have_their_s3_error_codes() {
    assert_codes(sentinel_rows![
        MultipartListingError::MultipartListingIdentity => ERR_MULTIPART_LISTING_IDENTITY,
        MultipartChecksumError::CompleteMultipartChecksumMismatch => ERR_BAD_DIGEST,
        MultipartChecksumError::CompleteMultipartChecksumTypeMismatch => ERR_BAD_DIGEST,
        MultipartChecksumError::MissingPartChecksum => ERR_INVALID_REQUEST,
        RequestError::InvalidArgument => ERR_ADMIN_INVALID_ARGUMENT,
        IamError::NoSuchPolicy => ERR_ADMIN_NO_SUCH_POLICY,
        IamError::NoSuchUser => ERR_ADMIN_NO_SUCH_USER,
        IamError::NoSuchUserLDAPWarn => ERR_ADMIN_NO_SUCH_USER_LDAP_WARN,
        IamError::NoSuchServiceAccount => ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND,
        IamError::NoSuchAccessKey => ERR_ADMIN_NO_SUCH_ACCESS_KEY,
        IamError::NoSuchGroup => ERR_ADMIN_NO_SUCH_GROUP,
        IamError::GroupNotEmpty => ERR_ADMIN_GROUP_NOT_EMPTY,
        IamError::GroupNameContainsReservedChars => ERR_ADMIN_INVALID_GROUP_NAME,
        BatchError::NoSuchJob => ERR_ADMIN_NO_SUCH_JOB,
        IamError::NoPolicyToAttachOrDetach => ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED,
        RequestError::SignatureMismatch => ERR_SIGNATURE_DOES_NOT_MATCH,
        RequestError::InvalidRange => ERR_INVALID_RANGE,
        RequestError::DataTooLarge => ERR_ENTITY_TOO_LARGE,
        RequestError::DataTooSmall => ERR_ENTITY_TOO_SMALL,
        AuthTokenError::Authentication => ERR_ACCESS_DENIED,
        auth::CredentialError::ContainsReservedChars => ERR_ADMIN_INVALID_ACCESS_KEY,
        auth::CredentialError::InvalidAccessKeyLength => ERR_ADMIN_INVALID_ACCESS_KEY,
        auth::CredentialError::InvalidSecretKeyLength => ERR_ADMIN_INVALID_SECRET_KEY,
        auth::CredentialError::NoAccessKeyWithSecretKey => ERR_ADMIN_NO_ACCESS_KEY,
        auth::CredentialError::NoSecretKeyWithAccessKey => ERR_ADMIN_NO_SECRET_KEY,
    ]);
}

#[test]
fn the_sentinel_errors_of_storage_and_encryption_have_their_s3_error_codes() {
    assert_codes(sentinel_rows![
        LifecycleError::InvalidStorageClass => ERR_INVALID_STORAGE_CLASS,
        ErasureError::ReadQuorum => ERR_SLOW_DOWN_READ,
        ErasureError::WriteQuorum => ERR_SLOW_DOWN_WRITE,
        StorageError::MaxVersionsExceeded => ERR_MAX_VERSIONS_EXCEEDED,
        EncryptionError::InvalidEncryptionParameters => ERR_INVALID_ENCRYPTION_PARAMETERS,
        EncryptionError::InvalidEncryptionParametersSSEC => ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC,
        crypto::SseError::InvalidEncryptionMethod => ERR_INVALID_ENCRYPTION_METHOD,
        crypto::SseError::InvalidEncryptionKeyID => ERR_INVALID_ENCRYPTION_KEY_ID,
        crypto::SseError::InvalidCustomerAlgorithm => ERR_INVALID_SSE_CUSTOMER_ALGORITHM,
        crypto::SseError::MissingCustomerKey => ERR_MISSING_SSE_CUSTOMER_KEY,
        crypto::SseError::MissingCustomerKeyMD5 => ERR_MISSING_SSE_CUSTOMER_KEY_MD5,
        crypto::SseError::CustomerKeyMD5Mismatch => ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH,
        TamperError::ObjectTampered => ERR_OBJECT_TAMPERED,
        EncryptionError::EncryptedObject => ERR_SSE_ENCRYPTED_OBJECT,
        EncryptionError::InvalidSSEParameters => ERR_INVALID_SSE_CUSTOMER_PARAMETERS,
        crypto::SseError::InvalidCustomerKey => ERR_ACCESS_DENIED,
        crypto::SseError::SecretKeyMismatch => ERR_ACCESS_DENIED,
        crypto::SseError::IncompatibleEncryptionMethod => ERR_INCOMPATIBLE_ENCRYPTION_METHOD,
        EncryptionError::KMSNotConfigured => ERR_KMS_NOT_CONFIGURED,
        EncryptionError::KMSKeyNotFound => ERR_KMS_KEY_NOT_FOUND_EXCEPTION,
        EncryptionError::KMSDefaultKeyAlreadyConfigured => ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED,
    ]);
}

#[test]
fn the_sentinel_errors_of_object_lock_and_the_server_state_have_their_s3_error_codes() {
    assert_codes(sentinel_rows![
        objectlock::ObjectLockError::InvalidRetentionDate => ERR_INVALID_RETENTION_DATE,
        objectlock::ObjectLockError::PastObjectLockRetainDate => ERR_PAST_OBJECT_LOCK_RETAIN_DATE,
        objectlock::ObjectLockError::UnknownWORMModeDirective => ERR_UNKNOWN_WORM_MODE_DIRECTIVE,
        objectlock::ObjectLockError::ObjectLockInvalidHeaders => ERR_OBJECT_LOCK_INVALID_HEADERS,
        objectlock::ObjectLockError::MalformedXML => ERR_MALFORMED_XML,
        RequestError::InvalidMaxParts => ERR_INVALID_MAX_PARTS,
        ioutil::HardLimitError::Overread => ERR_EXCESS_DATA,
        PeerError::ServerNotInitialized => ERR_SERVER_NOT_INITIALIZED,
        BucketMetadataError::BucketMetadataNotInitialized => ERR_BUCKET_METADATA_NOT_INITIALIZED,
        RequestError::InvalidDecompressedSize => ERR_INVALID_DECOMPRESSED_SIZE,
        dns::DnsError::NoEntriesFound => ERR_NO_SUCH_BUCKET,
    ]);
    let invalid_checksum = Error::from(hash::ERR_INVALID_CHECKSUM.clone());
    assert_eq!(to_api_error_code(&Ctx::background(), &invalid_checksum), ERR_INVALID_CHECKSUM);
}

#[test]
fn the_typed_errors_of_buckets_and_objects_have_their_s3_error_codes() {
    assert_codes(typed_rows![
        SlowDown::default() => ERR_SLOW_DOWN,
        StorageFull::default() => ERR_STORAGE_FULL,
        hash::BadDigest::default() => ERR_BAD_DIGEST,
        AllAccessDisabled::default() => ERR_ALL_ACCESS_DISABLED,
        IncompleteBody::default() => ERR_INCOMPLETE_BODY,
        ObjectExistsAsDirectory::default() => ERR_OBJECT_EXISTS_AS_DIRECTORY,
        PrefixAccessDenied::default() => ERR_ACCESS_DENIED,
        BucketNameInvalid::default() => ERR_INVALID_BUCKET_NAME,
        BucketNotFound::default() => ERR_NO_SUCH_BUCKET,
        BucketAlreadyOwnedByYou::default() => ERR_BUCKET_ALREADY_OWNED_BY_YOU,
        BucketNotEmpty::default() => ERR_BUCKET_NOT_EMPTY,
        BucketAlreadyExists::default() => ERR_BUCKET_ALREADY_EXISTS,
        BucketExists::default() => ERR_BUCKET_ALREADY_OWNED_BY_YOU,
        ObjectNotFound::default() => ERR_NO_SUCH_KEY,
        MethodNotAllowed::default() => ERR_METHOD_NOT_ALLOWED,
        ObjectLocked::default() => ERR_OBJECT_LOCKED,
        InvalidVersionID::default() => ERR_INVALID_VERSION_ID,
        VersionNotFound::default() => ERR_NO_SUCH_VERSION,
        ObjectAlreadyExists::default() => ERR_METHOD_NOT_ALLOWED,
        ObjectNameInvalid::default() => ERR_INVALID_OBJECT_NAME,
        ObjectNamePrefixAsSlash::default() => ERR_INVALID_OBJECT_NAME_PREFIX_SLASH,
    ]);
}

#[test]
fn the_typed_errors_of_uploads_and_hashes_have_their_s3_error_codes() {
    assert_codes(typed_rows![
        InvalidUploadID::default() => ERR_NO_SUCH_UPLOAD,
        InvalidPart::default() => ERR_INVALID_PART,
        InsufficientWriteQuorum::default() => ERR_SLOW_DOWN_WRITE,
        InsufficientReadQuorum::default() => ERR_SLOW_DOWN_READ,
        InvalidUploadIDKeyCombination::default() => ERR_NOT_IMPLEMENTED,
        MalformedUploadID::default() => ERR_NO_SUCH_UPLOAD,
        PartTooSmall::default() => ERR_ENTITY_TOO_SMALL,
        SignatureDoesNotMatch::default() => ERR_SIGNATURE_DOES_NOT_MATCH,
        hash::SHA256Mismatch::default() => ERR_CONTENT_SHA256_MISMATCH,
        hash::ChecksumMismatch::default() => ERR_CONTENT_CHECKSUM_MISMATCH,
        hash::SizeTooSmall::default() => ERR_ENTITY_TOO_SMALL,
        hash::SizeTooLarge::default() => ERR_ENTITY_TOO_LARGE,
        NotImplemented::default() => ERR_NOT_IMPLEMENTED,
        PartTooBig::default() => ERR_ENTITY_TOO_LARGE,
        UnsupportedMetadata::default() => ERR_UNSUPPORTED_METADATA,
    ]);
}

#[test]
fn the_typed_errors_of_bucket_configurations_and_remote_targets_have_their_s3_error_codes() {
    assert_codes(typed_rows![
        BucketPolicyNotFound::default() => ERR_NO_SUCH_BUCKET_POLICY,
        BucketLifecycleNotFound::default() => ERR_NO_SUCH_LIFECYCLE_CONFIGURATION,
        BucketSSEConfigNotFound::default() => ERR_NO_SUCH_BUCKET_SSE_CONFIG,
        BucketTaggingNotFound::default() => ERR_BUCKET_TAGGING_NOT_FOUND,
        BucketObjectLockConfigNotFound::default() => ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND,
        BucketQuotaConfigNotFound::default() => ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION,
        BucketReplicationConfigNotFound::default() => ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR,
        BucketRemoteDestinationNotFound::default() => ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR,
        BucketRemoteTargetNotFound::default() => ERR_REMOTE_TARGET_NOT_FOUND_ERROR,
        RemoteTargetConnectionErr::default() => ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
        BucketRemoteAlreadyExists::default() => ERR_BUCKET_REMOTE_ALREADY_EXISTS,
        BucketRemoteLabelInUse::default() => ERR_BUCKET_REMOTE_LABEL_IN_USE,
        BucketRemoteArnTypeInvalid::default() => ERR_BUCKET_REMOTE_ARN_TYPE_INVALID,
        BucketRemoteArnInvalid::default() => ERR_BUCKET_REMOTE_ARN_INVALID,
        BucketRemoteRemoveDisallowed::default() => ERR_BUCKET_REMOTE_REMOVE_DISALLOWED,
        BucketRemoteTargetNotVersioned::default() => ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR,
        BucketReplicationSourceNotVersioned::default() => ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR,
        TransitionStorageClassNotFound::default() => ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR,
        InvalidObjectState::default() => ERR_INVALID_OBJECT_STATE,
        PreConditionFailed::default() => ERR_PRECONDITION_FAILED,
    ]);
}

#[test]
fn the_typed_errors_of_notifications_and_the_backend_have_their_s3_error_codes() {
    assert_codes(typed_rows![
        BucketQuotaExceeded::default() => ERR_ADMIN_BUCKET_QUOTA_EXCEEDED,
        event::ErrInvalidEventName::default() => ERR_EVENT_NOTIFICATION,
        event::ErrInvalidARN::default() => ERR_ARN_NOTIFICATION,
        event::ErrARNNotFound { arn: Default::default() } => ERR_ARN_NOTIFICATION,
        event::ErrUnknownRegion::default() => ERR_REGION_NOTIFICATION,
        event::ErrInvalidFilterName::default() => ERR_FILTER_NAME_INVALID,
        event::ErrFilterNamePrefix::default() => ERR_FILTER_NAME_PREFIX,
        event::ErrFilterNameSuffix::default() => ERR_FILTER_NAME_SUFFIX,
        event::ErrInvalidFilterValue::default() => ERR_FILTER_VALUE_INVALID,
        event::ErrDuplicateEventName { event_name: Default::default() } => ERR_OVERLAPPING_CONFIGS,
        event::ErrDuplicateQueueConfiguration { queue: Default::default() } => ERR_OVERLAPPING_FILTER_NOTIFICATION,
        event::ErrUnsupportedConfiguration::default() => ERR_UNSUPPORTED_NOTIFICATION,
        OperationTimedOut::default() => ERR_REQUEST_TIMEDOUT,
        BackendDown::default() => ERR_BACKEND_DOWN,
        ObjectNameTooLong::default() => ERR_KEY_TOO_LONG_ERROR,
        dns::ErrInvalidBucketName(dns::Error { bucket: "b".into(), err: anyhow!("name") }) => ERR_INVALID_BUCKET_NAME,
        dns::ErrBucketConflict(dns::Error { bucket: "b".into(), err: anyhow!("conflict") }) => ERR_BUCKET_ALREADY_EXISTS,
    ]);
}

#[test]
fn an_error_nobody_knows_is_an_internal_error_and_a_declared_content_length_an_incomplete_body() {
    let ctx = Ctx::background();
    assert_eq!(to_api_error_code(&ctx, anyhow!("a broken thing")), ERR_INTERNAL_ERROR);
    assert_eq!(to_api_error_code(&ctx, anyhow!("request declared a Content-Length of 10 but only 4 bytes were sent")), ERR_INCOMPLETE_BODY);
}

#[test]
fn a_time_out_is_a_request_time_out_and_only_a_cancelled_context_is_a_disconnected_client() {
    let ctx = Ctx::background();
    let timed_out = Error::new(std::io::Error::new(std::io::ErrorKind::TimedOut, "slow peer"));
    assert_eq!(to_api_error_code(&ctx, &timed_out), ERR_REQUEST_TIMEDOUT);

    let cancelled = ctx.child();
    cancelled.cancel();
    assert_eq!(to_api_error_code(&cancelled, anyhow!("whatever")), ERR_CLIENT_DISCONNECTED);
    // a cancellation that arrives from below while the request is alive is not the client leaving
    let from_below = Error::from(s3lite_ctx::CtxError::Canceled);
    assert_eq!(to_api_error_code(&ctx, &from_below), ERR_CLIENT_DISCONNECTED);
    let expired = Error::from(s3lite_ctx::CtxError::DeadlineExceeded);
    assert_eq!(to_api_error_code(&ctx, &expired), ERR_REQUEST_TIMEDOUT);
}
