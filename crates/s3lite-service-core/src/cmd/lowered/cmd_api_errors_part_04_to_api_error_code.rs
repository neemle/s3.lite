//! Items lowered out of `cmd/api_errors/part_04_to_api_error_code` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::InsufficientWriteQuorum;
use s3lite_types::cmd::AllAccessDisabled;
use s3lite_types::cmd::BucketAlreadyExists;
use s3lite_types::cmd::BucketAlreadyOwnedByYou;
use s3lite_types::cmd::BucketExists;
use s3lite_types::cmd::BucketLifecycleNotFound;
use s3lite_types::cmd::BucketNameInvalid;
use s3lite_types::cmd::BucketNotEmpty;
use s3lite_types::cmd::BucketNotFound;
use s3lite_types::cmd::BucketObjectLockConfigNotFound;
use s3lite_types::cmd::BucketPolicyNotFound;
use s3lite_types::cmd::BucketQuotaConfigNotFound;
use s3lite_types::cmd::BucketQuotaExceeded;
use s3lite_types::cmd::BucketRemoteAlreadyExists;
use s3lite_types::cmd::BucketRemoteArnInvalid;
use s3lite_types::cmd::BucketRemoteArnTypeInvalid;
use s3lite_types::cmd::BucketRemoteDestinationNotFound;
use s3lite_types::cmd::BucketRemoteLabelInUse;
use s3lite_types::cmd::BucketRemoteRemoveDisallowed;
use s3lite_types::cmd::BucketRemoteTargetNotFound;
use s3lite_types::cmd::BucketRemoteTargetNotVersioned;
use s3lite_types::cmd::BucketReplicationConfigNotFound;
use s3lite_types::cmd::BucketReplicationSourceNotVersioned;
use s3lite_types::cmd::BucketSSEConfigNotFound;
use s3lite_types::cmd::BucketTaggingNotFound;
use s3lite_types::cmd::IncompleteBody;
use s3lite_types::cmd::InvalidObjectState;
use s3lite_types::cmd::InvalidVersionID;
use s3lite_types::cmd::MethodNotAllowed;
use s3lite_types::cmd::ObjectAlreadyExists;
use s3lite_types::cmd::ObjectExistsAsDirectory;
use s3lite_types::cmd::ObjectLocked;
use s3lite_types::cmd::ObjectNameInvalid;
use s3lite_types::cmd::ObjectNamePrefixAsSlash;
use s3lite_types::cmd::ObjectNameTooLong;
use s3lite_types::cmd::ObjectNotFound;
use s3lite_types::cmd::PrefixAccessDenied;
use s3lite_types::cmd::TransitionStorageClassNotFound;
use s3lite_types::cmd::VersionNotFound;
use crate::cmd::BucketMetadataError;
use s3lite_types::reloc::api_errors::APIError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::cmd::BackendDown;
use crate::cmd::BatchError;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_ADMIN_BUCKET_QUOTA_EXCEEDED;
use s3lite_types::reloc::api_errors::ERR_ADMIN_GROUP_NOT_EMPTY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_INVALID_ACCESS_KEY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_INVALID_ARGUMENT;
use s3lite_types::reloc::api_errors::ERR_ADMIN_INVALID_GROUP_NAME;
use s3lite_types::reloc::api_errors::ERR_ADMIN_INVALID_SECRET_KEY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_ACCESS_KEY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SECRET_KEY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_ACCESS_KEY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_GROUP;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_JOB;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_POLICY;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_USER;
use s3lite_types::reloc::api_errors::ERR_ADMIN_NO_SUCH_USER_LDAP_WARN;
use s3lite_types::reloc::api_errors::ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED;
use s3lite_types::reloc::api_errors::ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND;
use s3lite_types::reloc::api_errors::ERR_ALL_ACCESS_DISABLED;
use s3lite_types::reloc::api_errors::ERR_ARN_NOTIFICATION;
use s3lite_types::reloc::api_errors::ERR_BACKEND_DOWN;
use s3lite_types::reloc::api_errors::ERR_BAD_DIGEST;
use s3lite_types::reloc::api_errors::ERR_BUCKET_ALREADY_EXISTS;
use s3lite_types::reloc::api_errors::ERR_BUCKET_ALREADY_OWNED_BY_YOU;
use s3lite_types::reloc::api_errors::ERR_BUCKET_METADATA_NOT_INITIALIZED;
use s3lite_types::reloc::api_errors::ERR_BUCKET_NOT_EMPTY;
use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_ALREADY_EXISTS;
use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_ARN_INVALID;
use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_ARN_TYPE_INVALID;
use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_LABEL_IN_USE;
use s3lite_types::reloc::api_errors::ERR_BUCKET_REMOTE_REMOVE_DISALLOWED;
use s3lite_types::reloc::api_errors::ERR_BUCKET_TAGGING_NOT_FOUND;
use s3lite_types::reloc::api_errors::ERR_CLIENT_DISCONNECTED;
use s3lite_types::reloc::api_errors::ERR_CONTENT_CHECKSUM_MISMATCH;
use s3lite_types::reloc::api_errors::ERR_CONTENT_SHA256_MISMATCH;
use s3lite_types::reloc::api_errors::ERR_ENTITY_TOO_LARGE;
use s3lite_types::reloc::api_errors::ERR_ENTITY_TOO_SMALL;
use s3lite_types::reloc::api_errors::ERR_EVENT_NOTIFICATION;
use s3lite_types::reloc::api_errors::ERR_EXCESS_DATA;
use s3lite_types::reloc::api_errors::ERR_FILTER_NAME_INVALID;
use s3lite_types::reloc::api_errors::ERR_FILTER_NAME_PREFIX;
use s3lite_types::reloc::api_errors::ERR_FILTER_NAME_SUFFIX;
use s3lite_types::reloc::api_errors::ERR_FILTER_VALUE_INVALID;
use s3lite_types::reloc::api_errors::ERR_INCOMPATIBLE_ENCRYPTION_METHOD;
use s3lite_types::reloc::api_errors::ERR_INCOMPLETE_BODY;
use s3lite_types::reloc::api_errors::ERR_INTERNAL_ERROR;
use s3lite_types::reloc::api_errors::ERR_INVALID_BUCKET_NAME;
use s3lite_types::reloc::api_errors::ERR_INVALID_CHECKSUM;
use s3lite_types::reloc::api_errors::ERR_INVALID_DECOMPRESSED_SIZE;
use s3lite_types::reloc::api_errors::ERR_INVALID_ENCRYPTION_KEY_ID;
use s3lite_types::reloc::api_errors::ERR_INVALID_ENCRYPTION_METHOD;
use s3lite_types::reloc::api_errors::ERR_INVALID_ENCRYPTION_PARAMETERS;
use s3lite_types::reloc::api_errors::ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC;
use s3lite_types::reloc::api_errors::ERR_INVALID_MAX_PARTS;
use s3lite_types::reloc::api_errors::ERR_INVALID_OBJECT_NAME;
use s3lite_types::reloc::api_errors::ERR_INVALID_OBJECT_NAME_PREFIX_SLASH;
use s3lite_types::reloc::api_errors::ERR_INVALID_OBJECT_STATE;
use s3lite_types::reloc::api_errors::ERR_INVALID_PART;
use s3lite_types::reloc::api_errors::ERR_INVALID_RANGE;
use s3lite_types::reloc::api_errors::ERR_INVALID_REQUEST;
use s3lite_types::reloc::api_errors::ERR_INVALID_RETENTION_DATE;
use s3lite_types::reloc::api_errors::ERR_INVALID_SSE_CUSTOMER_ALGORITHM;
use s3lite_types::reloc::api_errors::ERR_INVALID_SSE_CUSTOMER_PARAMETERS;
use s3lite_types::reloc::api_errors::ERR_INVALID_STORAGE_CLASS;
use s3lite_types::reloc::api_errors::ERR_INVALID_VERSION_ID;
use s3lite_types::reloc::api_errors::ERR_KEY_TOO_LONG_ERROR;
use s3lite_types::reloc::api_errors::ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED;
use s3lite_types::reloc::api_errors::ERR_KMS_KEY_NOT_FOUND_EXCEPTION;
use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_XML;
use s3lite_types::reloc::api_errors::ERR_MAX_VERSIONS_EXCEEDED;
use s3lite_types::reloc::api_errors::ERR_METHOD_NOT_ALLOWED;
use s3lite_types::reloc::api_errors::ERR_MISSING_SSE_CUSTOMER_KEY;
use s3lite_types::reloc::api_errors::ERR_MISSING_SSE_CUSTOMER_KEY_MD5;
use s3lite_types::reloc::api_errors::ERR_MULTIPART_LISTING_IDENTITY;
use s3lite_types::reloc::api_errors::ERR_NOT_IMPLEMENTED;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_BUCKET;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_BUCKET_POLICY;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_BUCKET_SSE_CONFIG;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_KEY;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_LIFECYCLE_CONFIGURATION;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_UPLOAD;
use s3lite_types::reloc::api_errors::ERR_NO_SUCH_VERSION;
use s3lite_types::reloc::api_errors::ERR_OBJECT_EXISTS_AS_DIRECTORY;
use s3lite_types::reloc::api_errors::ERR_OBJECT_LOCKED;
use s3lite_types::reloc::api_errors::ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND;
use s3lite_types::reloc::api_errors::ERR_OBJECT_LOCK_INVALID_HEADERS;
use s3lite_types::reloc::api_errors::ERR_OBJECT_TAMPERED;
use s3lite_types::reloc::api_errors::ERR_OVERLAPPING_CONFIGS;
use s3lite_types::reloc::api_errors::ERR_OVERLAPPING_FILTER_NOTIFICATION;
use s3lite_types::reloc::api_errors::ERR_PAST_OBJECT_LOCK_RETAIN_DATE;
use s3lite_types::reloc::api_errors::ERR_PRECONDITION_FAILED;
use s3lite_types::reloc::api_errors::ERR_REGION_NOTIFICATION;
use s3lite_types::reloc::api_errors::ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR;
use s3lite_types::reloc::api_errors::ERR_REMOTE_TARGET_NOT_FOUND_ERROR;
use s3lite_types::reloc::api_errors::ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR;
use s3lite_types::reloc::api_errors::ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR;
use s3lite_types::reloc::api_errors::ERR_REPLICATION_REMOTE_CONNECTION_ERROR;
use s3lite_types::reloc::api_errors::ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR;
use s3lite_types::reloc::api_errors::ERR_REQUEST_TIMEDOUT;
use s3lite_types::reloc::api_errors::ERR_SERVER_NOT_INITIALIZED;
use s3lite_types::reloc::api_errors::ERR_SIGNATURE_DOES_NOT_MATCH;
use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN;
use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;
use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_WRITE;
use s3lite_types::reloc::api_errors::ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH;
use s3lite_types::reloc::api_errors::ERR_SSE_ENCRYPTED_OBJECT;
use s3lite_types::reloc::api_errors::ERR_STORAGE_FULL;
use s3lite_types::reloc::api_errors::ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR;
use s3lite_types::reloc::api_errors::ERR_UNKNOWN_WORM_MODE_DIRECTIVE;
use s3lite_types::reloc::api_errors::ERR_UNSUPPORTED_METADATA;
use s3lite_types::reloc::api_errors::ERR_UNSUPPORTED_NOTIFICATION;
use crate::cmd::EncryptionError;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use s3lite_types::domain::types::IamError;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_types::cmd::InvalidPart;
use s3lite_types::cmd::InvalidUploadID;
use s3lite_types::cmd::InvalidUploadIDKeyCombination;
use crate::cmd::LifecycleError;
use s3lite_types::cmd::MalformedUploadID;
use s3lite_types::cmd::MultipartChecksumError;
use crate::cmd::MultipartListingError;
use s3lite_types::cmd::NotImplemented;
use s3lite_types::cmd::OperationTimedOut;
use s3lite_types::cmd::PartTooBig;
use s3lite_types::cmd::PartTooSmall;
use s3lite_types::domain::types::PeerError;
use s3lite_types::cmd::PreConditionFailed;
use s3lite_types::cmd::RemoteTargetConnectionErr;
use s3lite_types::domain::types::RequestError;
use s3lite_types::cmd::SignatureDoesNotMatch;
use s3lite_types::cmd::SlowDown;
use s3lite_types::cmd::StorageError;
use s3lite_types::cmd::StorageFull;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_types::cmd::UnsupportedMetadata;
use crate::cmd::context_canceled;
use std::sync::LazyLock;
use s3lite_auth::auth;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use crate::internal::event;
use s3lite_hash::internal::hash;
use s3lite_kernel::internal::ioutil;
use s3lite_ctx::Ctx;

// A row of an error classification table: the first row whose `matches` accepts the probe decides the code.
pub(crate) struct Rule {
    pub matches: fn(&ErrorProbe) -> bool,
    pub code: APIErrorCode,
}

// The error being classified: the whole chain (`err`) and its deepest cause (`leaf`, Go's unwrapAll). Every check reads
// these two borrows and never a copy: `&Error -> Error` copies keep only registered types, so a typed error that was not
// registered (IamError, RequestError, a Shared reader failure, ...) turned into InternalError.
pub(crate) struct ErrorProbe<'a> {
    pub err: &'a Error,
    pub leaf: &'a (dyn std::error::Error + 'static),
}

impl<'a> ErrorProbe<'a> {
    pub fn new(err: &'a Error) -> Self {
        Self { err, leaf: err.root_cause() }
    }

    // Is the leaf the sentinel `expected`?
    pub(crate) fn has<Sentinel: std::error::Error + PartialEq + 'static>(&self, expected: &Sentinel) -> bool {
        s3lite_errkit::has(self.leaf, expected)
    }

    // Is the leaf, or an error it carries (the payload of an `io::Error`, a `Shared` failure), of type `Typed`?
    pub(crate) fn is_typed<Typed: std::error::Error + 'static>(&self) -> bool {
        s3lite_errkit::find::<_, Typed>(self.leaf).is_some()
    }

    pub(crate) fn first_code(&self, rules: &[Rule]) -> Option<APIErrorCode> {
        rules.iter().find(|rule| (rule.matches)(self)).map(|rule| rule.code)
    }
}

// A row that matches a sentinel error value.
macro_rules! by_value {
    ($sentinel:expr => $code:expr) => {
        Rule { matches: |probe| probe.has(&$sentinel), code: $code }
    };
}

// A row that matches an error type.
macro_rules! by_type {
    ($typed:ty => $code:expr) => {
        Rule { matches: |probe| probe.is_typed::<$typed>(), code: $code }
    };
}

// Sentinel errors (Go: switch err { ... }), checked in order.
pub(crate) const SENTINEL_RULES: &[Rule] = &[
    by_value!(MultipartListingError::MultipartListingIdentity => ERR_MULTIPART_LISTING_IDENTITY),
    by_value!(MultipartChecksumError::CompleteMultipartChecksumMismatch => ERR_BAD_DIGEST),
    by_value!(MultipartChecksumError::CompleteMultipartChecksumTypeMismatch => ERR_BAD_DIGEST),
    by_value!(MultipartChecksumError::MissingPartChecksum => ERR_INVALID_REQUEST),
    by_value!(RequestError::InvalidArgument => ERR_ADMIN_INVALID_ARGUMENT),
    by_value!(IamError::NoSuchPolicy => ERR_ADMIN_NO_SUCH_POLICY),
    by_value!(IamError::NoSuchUser => ERR_ADMIN_NO_SUCH_USER),
    by_value!(IamError::NoSuchUserLDAPWarn => ERR_ADMIN_NO_SUCH_USER_LDAP_WARN),
    by_value!(IamError::NoSuchServiceAccount => ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND),
    by_value!(IamError::NoSuchAccessKey => ERR_ADMIN_NO_SUCH_ACCESS_KEY),
    by_value!(IamError::NoSuchGroup => ERR_ADMIN_NO_SUCH_GROUP),
    by_value!(IamError::GroupNotEmpty => ERR_ADMIN_GROUP_NOT_EMPTY),
    by_value!(IamError::GroupNameContainsReservedChars => ERR_ADMIN_INVALID_GROUP_NAME),
    by_value!(BatchError::NoSuchJob => ERR_ADMIN_NO_SUCH_JOB),
    by_value!(IamError::NoPolicyToAttachOrDetach => ERR_ADMIN_POLICY_CHANGE_ALREADY_APPLIED),
    by_value!(RequestError::SignatureMismatch => ERR_SIGNATURE_DOES_NOT_MATCH),
    by_value!(RequestError::InvalidRange => ERR_INVALID_RANGE),
    by_value!(RequestError::DataTooLarge => ERR_ENTITY_TOO_LARGE),
    by_value!(RequestError::DataTooSmall => ERR_ENTITY_TOO_SMALL),
    by_value!(AuthTokenError::Authentication => ERR_ACCESS_DENIED),
    by_value!(auth::CredentialError::ContainsReservedChars => ERR_ADMIN_INVALID_ACCESS_KEY),
    by_value!(auth::CredentialError::InvalidAccessKeyLength => ERR_ADMIN_INVALID_ACCESS_KEY),
    by_value!(auth::CredentialError::InvalidSecretKeyLength => ERR_ADMIN_INVALID_SECRET_KEY),
    by_value!(auth::CredentialError::NoAccessKeyWithSecretKey => ERR_ADMIN_NO_ACCESS_KEY),
    by_value!(auth::CredentialError::NoSecretKeyWithAccessKey => ERR_ADMIN_NO_SECRET_KEY),
    by_value!(LifecycleError::InvalidStorageClass => ERR_INVALID_STORAGE_CLASS),
    by_value!(ErasureError::ReadQuorum => ERR_SLOW_DOWN_READ),
    by_value!(ErasureError::WriteQuorum => ERR_SLOW_DOWN_WRITE),
    by_value!(StorageError::MaxVersionsExceeded => ERR_MAX_VERSIONS_EXCEEDED),
    by_value!(EncryptionError::InvalidEncryptionParameters => ERR_INVALID_ENCRYPTION_PARAMETERS),
    by_value!(EncryptionError::InvalidEncryptionParametersSSEC => ERR_INVALID_ENCRYPTION_PARAMETERS_SSEC),
    by_value!(crypto::SseError::InvalidEncryptionMethod => ERR_INVALID_ENCRYPTION_METHOD),
    by_value!(crypto::SseError::InvalidEncryptionKeyID => ERR_INVALID_ENCRYPTION_KEY_ID),
    by_value!(crypto::SseError::InvalidCustomerAlgorithm => ERR_INVALID_SSE_CUSTOMER_ALGORITHM),
    by_value!(crypto::SseError::MissingCustomerKey => ERR_MISSING_SSE_CUSTOMER_KEY),
    by_value!(crypto::SseError::MissingCustomerKeyMD5 => ERR_MISSING_SSE_CUSTOMER_KEY_MD5),
    by_value!(crypto::SseError::CustomerKeyMD5Mismatch => ERR_SSE_CUSTOMER_KEY_MD5_MISMATCH),
    by_value!(TamperError::ObjectTampered => ERR_OBJECT_TAMPERED),
    by_value!(EncryptionError::EncryptedObject => ERR_SSE_ENCRYPTED_OBJECT),
    by_value!(EncryptionError::InvalidSSEParameters => ERR_INVALID_SSE_CUSTOMER_PARAMETERS),
    by_value!(crypto::SseError::InvalidCustomerKey => ERR_ACCESS_DENIED),
    by_value!(crypto::SseError::SecretKeyMismatch => ERR_ACCESS_DENIED),
    by_value!(crypto::SseError::IncompatibleEncryptionMethod => ERR_INCOMPATIBLE_ENCRYPTION_METHOD),
    by_value!(EncryptionError::KMSNotConfigured => ERR_KMS_NOT_CONFIGURED),
    by_value!(EncryptionError::KMSKeyNotFound => ERR_KMS_KEY_NOT_FOUND_EXCEPTION),
    by_value!(EncryptionError::KMSDefaultKeyAlreadyConfigured => ERR_KMS_DEFAULT_KEY_ALREADY_CONFIGURED),
    Rule { matches: |probe| s3lite_ctx::is_canceled(probe.err), code: ERR_CLIENT_DISCONNECTED },
    Rule { matches: |probe| s3lite_ctx::is_deadline_exceeded(probe.err), code: ERR_REQUEST_TIMEDOUT },
    by_value!(objectlock::ObjectLockError::InvalidRetentionDate => ERR_INVALID_RETENTION_DATE),
    by_value!(objectlock::ObjectLockError::PastObjectLockRetainDate => ERR_PAST_OBJECT_LOCK_RETAIN_DATE),
    by_value!(objectlock::ObjectLockError::UnknownWORMModeDirective => ERR_UNKNOWN_WORM_MODE_DIRECTIVE),
    by_value!(objectlock::ObjectLockError::ObjectLockInvalidHeaders => ERR_OBJECT_LOCK_INVALID_HEADERS),
    by_value!(objectlock::ObjectLockError::MalformedXML => ERR_MALFORMED_XML),
    by_value!(RequestError::InvalidMaxParts => ERR_INVALID_MAX_PARTS),
    by_value!(ioutil::HardLimitError::Overread => ERR_EXCESS_DATA),
    by_value!(PeerError::ServerNotInitialized => ERR_SERVER_NOT_INITIALIZED),
    by_value!(BucketMetadataError::BucketMetadataNotInitialized => ERR_BUCKET_METADATA_NOT_INITIALIZED),
    by_value!(hash::ERR_INVALID_CHECKSUM => ERR_INVALID_CHECKSUM),
];

// Typed errors (Go: switch err.(type) { ... }), checked in order.
pub(crate) const TYPED_RULES: &[Rule] = &[
    by_type!(SlowDown => ERR_SLOW_DOWN),
    by_type!(StorageFull => ERR_STORAGE_FULL),
    by_type!(hash::BadDigest => ERR_BAD_DIGEST),
    by_type!(AllAccessDisabled => ERR_ALL_ACCESS_DISABLED),
    by_type!(IncompleteBody => ERR_INCOMPLETE_BODY),
    by_type!(ObjectExistsAsDirectory => ERR_OBJECT_EXISTS_AS_DIRECTORY),
    by_type!(PrefixAccessDenied => ERR_ACCESS_DENIED),
    by_type!(BucketNameInvalid => ERR_INVALID_BUCKET_NAME),
    by_type!(BucketNotFound => ERR_NO_SUCH_BUCKET),
    by_type!(BucketAlreadyOwnedByYou => ERR_BUCKET_ALREADY_OWNED_BY_YOU),
    by_type!(BucketNotEmpty => ERR_BUCKET_NOT_EMPTY),
    by_type!(BucketAlreadyExists => ERR_BUCKET_ALREADY_EXISTS),
    by_type!(BucketExists => ERR_BUCKET_ALREADY_OWNED_BY_YOU),
    by_type!(ObjectNotFound => ERR_NO_SUCH_KEY),
    by_type!(MethodNotAllowed => ERR_METHOD_NOT_ALLOWED),
    by_type!(ObjectLocked => ERR_OBJECT_LOCKED),
    by_type!(InvalidVersionID => ERR_INVALID_VERSION_ID),
    by_type!(VersionNotFound => ERR_NO_SUCH_VERSION),
    by_type!(ObjectAlreadyExists => ERR_METHOD_NOT_ALLOWED),
    by_type!(ObjectNameInvalid => ERR_INVALID_OBJECT_NAME),
    by_type!(ObjectNamePrefixAsSlash => ERR_INVALID_OBJECT_NAME_PREFIX_SLASH),
    by_type!(InvalidUploadID => ERR_NO_SUCH_UPLOAD),
    by_type!(InvalidPart => ERR_INVALID_PART),
    by_type!(InsufficientWriteQuorum => ERR_SLOW_DOWN_WRITE),
    by_type!(InsufficientReadQuorum => ERR_SLOW_DOWN_READ),
    by_type!(InvalidUploadIDKeyCombination => ERR_NOT_IMPLEMENTED),
    by_type!(MalformedUploadID => ERR_NO_SUCH_UPLOAD),
    by_type!(PartTooSmall => ERR_ENTITY_TOO_SMALL),
    by_type!(SignatureDoesNotMatch => ERR_SIGNATURE_DOES_NOT_MATCH),
    by_type!(hash::SHA256Mismatch => ERR_CONTENT_SHA256_MISMATCH),
    by_type!(hash::ChecksumMismatch => ERR_CONTENT_CHECKSUM_MISMATCH),
    by_type!(hash::SizeTooSmall => ERR_ENTITY_TOO_SMALL),
    by_type!(hash::SizeTooLarge => ERR_ENTITY_TOO_LARGE),
    by_type!(NotImplemented => ERR_NOT_IMPLEMENTED),
    by_type!(PartTooBig => ERR_ENTITY_TOO_LARGE),
    by_type!(UnsupportedMetadata => ERR_UNSUPPORTED_METADATA),
    by_type!(BucketPolicyNotFound => ERR_NO_SUCH_BUCKET_POLICY),
    by_type!(BucketLifecycleNotFound => ERR_NO_SUCH_LIFECYCLE_CONFIGURATION),
    by_type!(BucketSSEConfigNotFound => ERR_NO_SUCH_BUCKET_SSE_CONFIG),
    by_type!(BucketTaggingNotFound => ERR_BUCKET_TAGGING_NOT_FOUND),
    by_type!(BucketObjectLockConfigNotFound => ERR_OBJECT_LOCK_CONFIGURATION_NOT_FOUND),
    by_type!(BucketQuotaConfigNotFound => ERR_ADMIN_NO_SUCH_QUOTA_CONFIGURATION),
    by_type!(BucketReplicationConfigNotFound => ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR),
    by_type!(BucketRemoteDestinationNotFound => ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR),
    by_type!(BucketRemoteTargetNotFound => ERR_REMOTE_TARGET_NOT_FOUND_ERROR),
    by_type!(RemoteTargetConnectionErr => ERR_REPLICATION_REMOTE_CONNECTION_ERROR),
    by_type!(BucketRemoteAlreadyExists => ERR_BUCKET_REMOTE_ALREADY_EXISTS),
    by_type!(BucketRemoteLabelInUse => ERR_BUCKET_REMOTE_LABEL_IN_USE),
    by_type!(BucketRemoteArnTypeInvalid => ERR_BUCKET_REMOTE_ARN_TYPE_INVALID),
    by_type!(BucketRemoteArnInvalid => ERR_BUCKET_REMOTE_ARN_INVALID),
    by_type!(BucketRemoteRemoveDisallowed => ERR_BUCKET_REMOTE_REMOVE_DISALLOWED),
    by_type!(BucketRemoteTargetNotVersioned => ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR),
    by_type!(BucketReplicationSourceNotVersioned => ERR_REPLICATION_SOURCE_NOT_VERSIONED_ERROR),
    by_type!(TransitionStorageClassNotFound => ERR_TRANSITION_STORAGE_CLASS_NOT_FOUND_ERROR),
    by_type!(InvalidObjectState => ERR_INVALID_OBJECT_STATE),
    by_type!(PreConditionFailed => ERR_PRECONDITION_FAILED),
    by_type!(BucketQuotaExceeded => ERR_ADMIN_BUCKET_QUOTA_EXCEEDED),
    by_type!(event::ErrInvalidEventName => ERR_EVENT_NOTIFICATION),
    by_type!(event::ErrInvalidARN => ERR_ARN_NOTIFICATION),
    by_type!(event::ErrARNNotFound => ERR_ARN_NOTIFICATION),
    by_type!(event::ErrUnknownRegion => ERR_REGION_NOTIFICATION),
    by_type!(event::ErrInvalidFilterName => ERR_FILTER_NAME_INVALID),
    by_type!(event::ErrFilterNamePrefix => ERR_FILTER_NAME_PREFIX),
    by_type!(event::ErrFilterNameSuffix => ERR_FILTER_NAME_SUFFIX),
    by_type!(event::ErrInvalidFilterValue => ERR_FILTER_VALUE_INVALID),
    by_type!(event::ErrDuplicateEventName => ERR_OVERLAPPING_CONFIGS),
    by_type!(event::ErrDuplicateQueueConfiguration => ERR_OVERLAPPING_FILTER_NOTIFICATION),
    by_type!(event::ErrUnsupportedConfiguration => ERR_UNSUPPORTED_NOTIFICATION),
    by_type!(OperationTimedOut => ERR_REQUEST_TIMEDOUT),
    by_type!(BackendDown => ERR_BACKEND_DOWN),
    by_type!(ObjectNameTooLong => ERR_KEY_TOO_LONG_ERROR),
    by_type!(dns::ErrInvalidBucketName => ERR_INVALID_BUCKET_NAME),
    by_type!(dns::ErrBucketConflict => ERR_BUCKET_ALREADY_EXISTS),
];

// toAPIErrorCode - Converts embedded errors. Convenience
// function written to handle all cases where we have known types of
// errors returned by underlying layers.
pub fn to_api_error_code(ctx: &Ctx, err: impl std::borrow::Borrow<Error>) -> APIErrorCode {
    let err: &Error = std::borrow::Borrow::borrow(&err);
    // TODO(port): `if err == nil { return ErrNone }` -- err is never nil in Rust

    // Errors that are generated by net.Conn and any context errors must be handled here.
    if s3lite_errkit::has_io_kind(err, std::io::ErrorKind::TimedOut) || s3lite_ctx::is_deadline_exceeded(err) {
        return ERR_REQUEST_TIMEDOUT;
    }

    // Only return ErrClientDisconnected if the provided context is actually canceled.
    // This way downstream context.Canceled will still report ErrRequestTimedout
    if context_canceled(ctx) && ctx.err() == Some(s3lite_ctx::CtxError::Canceled) {
        return ERR_CLIENT_DISCONNECTED;
    }

    let probe = ErrorProbe::new(err);
    // Compression errors override the sentinel match.
    if probe.has(&RequestError::InvalidDecompressedSize) {
        return ERR_INVALID_DECOMPRESSED_SIZE;
    }
    if let Some(code) = probe.first_code(SENTINEL_RULES) {
        return code;
    }

    // etcd specific errors, a key is always a bucket for us return
    // ErrNoSuchBucket in such a case.
    if probe.has(&dns::DnsError::NoEntriesFound) {
        return ERR_NO_SUCH_BUCKET;
    }

    if let Some(code) = probe.first_code(TYPED_RULES) {
        return code;
    }
    if probe.leaf.to_string().contains("request declared a Content-Length") {
        return ERR_INCOMPLETE_BODY;
    }
    ERR_INTERNAL_ERROR
}

pub static NO_ERROR: LazyLock<APIError> = LazyLock::new(APIError::default);
