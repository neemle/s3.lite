//! PORT OF go-src/cmd/object-api-errors.go (854 lines)

#![warn(unused_must_use)]

// Go `type X GenericError` + `func (e X) Error() string`: every such type gets
// the same four fields as GenericError (the cause is a `Shared`, so the error stays Clone) and Display. Go defines
// `type X GenericError` without the Unwrap method of GenericError, so errors.Unwrap / unwrapAll stop at these types:
// the std::error::Error impl has no source. `generic_error_type!` adds that impl; `generic_error_fields!` leaves it
// to the type (InsufficientWriteQuorum unwraps to its cause).
macro_rules! generic_error_fields {
    ($name:ident, |$e:ident| $msg:expr_2021) => {
        #[derive(Debug, Default, Clone)]
        pub struct $name {
            pub bucket: String,
            pub object: String,
            pub version_id: String,
            pub err: Option<s3lite_errkit::Shared>,
        }
        impl $name {
            pub fn error(&self) -> String {
                let $e = self;
                let _ = &$e;
                $msg
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.error())
            }
        }
        // identity of a failure is where it happened; the wrapped cause is not part of it (`s3lite_errkit::has`)
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.bucket == other.bucket && self.object == other.object && self.version_id == other.version_id
            }
        }
    };
}

macro_rules! generic_error_type {
    ($name:ident, |$e:ident| $msg:expr_2021) => {
        generic_error_fields!($name, |$e| $msg);
        impl std::error::Error for $name {}
    };
}

// paramErr - an object layer error of type `$T` with the given fields set from the positional params.
macro_rules! param_err {
    ($T:ident, $params:ident, $($field:ident = $param:ident),*) => {{
        let mut api_err = $T::default();
        $(api_err.$field = $param($params);)*
        Error::new(api_err)
    }};
}

mod object_err;
mod object_info_error;
mod object_err_builder;
mod object_err_rule;
mod constants;
mod signature_does_not_match;
mod storage_full;
mod slow_down;
mod rq_err_type;
mod insufficient_read_quorum;
mod insufficient_write_quorum_impls;
mod generic_error;
mod invalid_upload_id_key_combination;
mod remote_target_connection_err;
mod bucket_remote_identical_to_source;
mod invalid_range;
mod operation_timed_out;
mod malformed_upload_id;
mod invalid_upload_id;
mod invalid_part;
mod sentinel_wrap;
mod part_too_small;
mod part_too_big;
mod backend_down;
mod not_implemented;
mod multipart_checksum_error;
mod unsupported_metadata;
mod pre_condition_failed;
mod replication_permission_check;

pub use object_err::{
    complete_multipart_checksum_mismatch, complete_multipart_checksum_type_mismatch,
    is_data_movement_over_write_err, is_data_movement_superseded, is_err_bucket_not_found,
    is_err_invalid_range, is_err_method_not_allowed, is_err_object_not_found,
    is_err_precondition_failed, is_err_read_quorum, is_err_signature_does_not_match,
    is_err_version_not_found, is_err_write_quorum, is_replication_permission_check,
    missing_part_checksum, object_info_of_err, to_object_err, with_object_info,
};
pub(crate) use object_info_error::ObjectInfoError;
pub use constants::{RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES};
pub use signature_does_not_match::SignatureDoesNotMatch;
pub use storage_full::StorageFull;
pub use slow_down::SlowDown;
pub use rq_err_type::RQErrType;
pub use insufficient_read_quorum::InsufficientReadQuorum;
pub use generic_error::GenericError;
pub use invalid_upload_id_key_combination::InvalidUploadIDKeyCombination;
pub use remote_target_connection_err::RemoteTargetConnectionErr;
pub use bucket_remote_identical_to_source::BucketRemoteIdenticalToSource;
pub use invalid_range::InvalidRange;
pub use operation_timed_out::OperationTimedOut;
pub use malformed_upload_id::MalformedUploadID;
pub use invalid_upload_id::InvalidUploadID;
pub use invalid_part::InvalidPart;
pub(crate) use sentinel_wrap::SentinelWrap;
pub use part_too_small::PartTooSmall;
pub use part_too_big::PartTooBig;
pub use backend_down::BackendDown;
pub use not_implemented::NotImplemented;
pub use multipart_checksum_error::MultipartChecksumError;
pub use unsupported_metadata::UnsupportedMetadata;
pub use pre_condition_failed::PreConditionFailed;
pub use replication_permission_check::ReplicationPermissionCheck;

use object_err::{anyhow_source, bucket_err_rules, object_err_rules, quorum_err_rules};
use object_err_builder::{ObjectErrBuilder};
use object_err_rule::{ObjectErrRule};
use constants::{OBJECT_ERR_RULES};

use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::storage_errors::StorageError;
use crate::domain::types::erasure_errors::ErasureError;
use crate::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Error;
use s3lite_kernel::domain::kernel::miscutil::unwrap_all;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, decode_dir_object};
use serde::{Deserialize, Serialize};
use s3lite_errkit::Shared;
use crate::reloc::erasure::DataMovementError;

// InsufficientWriteQuorum storage cannot satisfy quorum for write operation.
// type InsufficientWriteQuorum GenericError
generic_error_fields!(InsufficientWriteQuorum, |error| "Storage resources are insufficient for the write operation ".to_string() + &error.bucket + "/" + &error.object);

// InvalidArgument incorrect input argument
generic_error_type!(InvalidArgument, |invalid_argument| {
    if let Some(error) = &invalid_argument.err {
        "Invalid arguments provided for ".to_string() + &invalid_argument.bucket + "/" + &invalid_argument.object + ": (" + &error.to_string() + ")"
    } else {
        "Invalid arguments provided for ".to_string() + &invalid_argument.bucket + "/" + &invalid_argument.object
    }
});

// BucketNotFound bucket does not exist.
generic_error_type!(BucketNotFound, |error| "Bucket not found: ".to_string() + &error.bucket);

// BucketAlreadyExists the requested bucket name is not available.
generic_error_type!(BucketAlreadyExists, |error| "The requested bucket name is not available. The bucket namespace is shared by all users of the system. Please select a different name and try again.".to_string());

// BucketAlreadyOwnedByYou already owned by you.
generic_error_type!(BucketAlreadyOwnedByYou, |error| "Bucket already owned by you: ".to_string() + &error.bucket);

// BucketNotEmpty bucket is not empty.
generic_error_type!(BucketNotEmpty, |error| "Bucket not empty: ".to_string() + &error.bucket);

// InvalidVersionID invalid version id
generic_error_type!(InvalidVersionID, |error| "Invalid version id: ".to_string() + &error.bucket + "/" + &error.object + "(" + &error.version_id + ")");

// VersionNotFound version does not exist.
generic_error_type!(VersionNotFound, |error| "Version not found: ".to_string() + &error.bucket + "/" + &error.object + "(" + &error.version_id + ")");

// ObjectNotFound object does not exist.
generic_error_type!(ObjectNotFound, |error| "Object not found: ".to_string() + &error.bucket + "/" + &error.object);

// MethodNotAllowed on the object
generic_error_type!(MethodNotAllowed, |error| "Method not allowed: ".to_string() + &error.bucket + "/" + &error.object);

// ObjectLocked object is currently WORM protected.
generic_error_type!(ObjectLocked, |error| "Object is WORM protected and cannot be overwritten: ".to_string() + &error.bucket + "/" + &error.object + "(" + &error.version_id + ")");

// ObjectAlreadyExists object already exists.
generic_error_type!(ObjectAlreadyExists, |error| "Object: ".to_string() + &error.bucket + "/" + &error.object + " already exists");

// ObjectExistsAsDirectory object already exists as a directory.
generic_error_type!(ObjectExistsAsDirectory, |error| "Object exists on : ".to_string() + &error.bucket + " as directory " + &error.object);

// PrefixAccessDenied object access is denied.
generic_error_type!(PrefixAccessDenied, |error| "Prefix access is denied: ".to_string() + &error.bucket + SLASH_SEPARATOR + &error.object);

// BucketExists bucket exists.
generic_error_type!(BucketExists, |error| "Bucket exists: ".to_string() + &error.bucket);

// BucketPolicyNotFound - no bucket policy found.
generic_error_type!(BucketPolicyNotFound, |error| "No bucket policy configuration found for bucket: ".to_string() + &error.bucket);

// BucketLifecycleNotFound - no bucket lifecycle found.
generic_error_type!(BucketLifecycleNotFound, |error| "No bucket lifecycle configuration found for bucket : ".to_string() + &error.bucket);

// BucketSSEConfigNotFound - no bucket encryption found
generic_error_type!(BucketSSEConfigNotFound, |error| "No bucket encryption configuration found for bucket: ".to_string() + &error.bucket);

// BucketTaggingNotFound - no bucket tags found
generic_error_type!(BucketTaggingNotFound, |error| "No bucket tags found for bucket: ".to_string() + &error.bucket);

// BucketObjectLockConfigNotFound - no bucket object lock config found
generic_error_type!(BucketObjectLockConfigNotFound, |error| "No bucket object lock configuration found for bucket: ".to_string() + &error.bucket);

// BucketQuotaConfigNotFound - no bucket quota config found.
generic_error_type!(BucketQuotaConfigNotFound, |error| "No quota config found for bucket : ".to_string() + &error.bucket);

// BucketQuotaExceeded - bucket quota exceeded.
generic_error_type!(BucketQuotaExceeded, |error| "Bucket quota exceeded for bucket: ".to_string() + &error.bucket);

// BucketReplicationConfigNotFound - no bucket replication config found
generic_error_type!(BucketReplicationConfigNotFound, |error| "The replication configuration was not found: ".to_string() + &error.bucket);

// BucketRemoteDestinationNotFound bucket does not exist.
generic_error_type!(BucketRemoteDestinationNotFound, |error| "Destination bucket does not exist: ".to_string() + &error.bucket);

// BucketRemoteTargetNotFound remote target does not exist.
generic_error_type!(BucketRemoteTargetNotFound, |error| "Remote target not found: ".to_string() + &error.bucket);

// BucketRemoteAlreadyExists remote already exists for this target type.
generic_error_type!(BucketRemoteAlreadyExists, |error| "Remote already exists for this bucket: ".to_string() + &error.bucket);

// BucketRemoteLabelInUse remote already exists for this target label.
generic_error_type!(BucketRemoteLabelInUse, |error| "Remote with this label already exists for this bucket: ".to_string() + &error.bucket);

// BucketRemoteArnTypeInvalid arn type for remote is not valid.
generic_error_type!(BucketRemoteArnTypeInvalid, |error| "Remote ARN type not valid: ".to_string() + &error.bucket);

// BucketRemoteArnInvalid arn needs to be specified.
generic_error_type!(BucketRemoteArnInvalid, |error| "Remote ARN has invalid format: ".to_string() + &error.bucket);

// BucketRemoteRemoveDisallowed when replication configuration exists
generic_error_type!(BucketRemoteRemoveDisallowed, |error| "Replication configuration exists with this ARN:".to_string() + &error.bucket);

// BucketRemoteTargetNotVersioned remote target does not have versioning enabled.
generic_error_type!(BucketRemoteTargetNotVersioned, |error| "Remote target does not have versioning enabled: ".to_string() + &error.bucket);

// BucketReplicationSourceNotVersioned replication source does not have versioning enabled.
generic_error_type!(BucketReplicationSourceNotVersioned, |error| "Replication source does not have versioning enabled: ".to_string() + &error.bucket);

// TransitionStorageClassNotFound remote tier not configured.
generic_error_type!(TransitionStorageClassNotFound, |error| "Transition storage class not found ".to_string());

// InvalidObjectState restore-object doesn't apply for the current state of the object.
generic_error_type!(InvalidObjectState, |error| "The operation is not valid for the current state of the object ".to_string() + &error.bucket + "/" + &error.object + "(" + &error.version_id + ")");

// Bucket related errors.

// BucketNameInvalid - bucketname provided is invalid.
// Error returns string an error formatted as the given text.
generic_error_type!(BucketNameInvalid, |error| "Bucket name invalid: ".to_string() + &error.bucket);

// Object related errors.

// ObjectNameInvalid - object name provided is invalid.
// Error returns string an error formatted as the given text.
generic_error_type!(ObjectNameInvalid, |error| "Object name invalid: ".to_string() + &error.bucket + "/" + &error.object);

// ObjectNameTooLong - object name too long.
// Error returns string an error formatted as the given text.
generic_error_type!(ObjectNameTooLong, |error| "Object name too long: ".to_string() + &error.bucket + "/" + &error.object);

// ObjectNamePrefixAsSlash - object name has a slash as prefix.
// Error returns string an error formatted as the given text.
generic_error_type!(ObjectNamePrefixAsSlash, |error| "Object name contains forward slash as prefix: ".to_string() + &error.bucket + "/" + &error.object);

// AllAccessDisabled All access to this object has been disabled
// Error returns string an error formatted as the given text.
generic_error_type!(AllAccessDisabled, |error| "All access to this object has been disabled".to_string());

// IncompleteBody You did not provide the number of bytes specified by the Content-Length HTTP header.
// Error returns string an error formatted as the given text.
generic_error_type!(IncompleteBody, |error| error.bucket.clone() + "/" + &error.object + " has incomplete body");

// ObjectTooLarge error returned when the size of the object > max object size allowed (5G) per request.
generic_error_type!(ObjectTooLarge, |error| "size of the object greater than what is allowed(5G)".to_string());

// ObjectTooSmall error returned when the size of the object < what is expected.
generic_error_type!(ObjectTooSmall, |error| "size of the object less than what is expected".to_string());

// DataMovementOverwriteErr - captures the error when a data movement activity
// like rebalance incorrectly tries to overwrite an object.
// type DataMovementOverwriteErr GenericError
generic_error_type!(DataMovementOverwriteErr, |de| {
    let mut obj_info_str = format!("bucket={} object={}", de.bucket, de.object);
    if de.version_id != "" {
        obj_info_str = format!("{} version-id={}", obj_info_str, de.version_id);
    }
    if de.err.as_ref().map(|error| s3lite_errkit::has(error, &DataMovementError::DataMovementSuperseded)).unwrap_or(false) {
        return format!("data movement skipped, another pool holds a newer copy of {}", obj_info_str);
    }
    format!("invalid data movement operation, source and destination pool are the same for {}", obj_info_str)
});
