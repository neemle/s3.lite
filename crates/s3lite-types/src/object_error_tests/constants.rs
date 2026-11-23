use crate::cmd::httprange::{HTTPRangeSpec, HTTPRangeSpecMethods, parse_request_range_spec};
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::object_api_errors::{
    AllAccessDisabled, BucketAlreadyExists, BucketAlreadyOwnedByYou, BucketExists,
    BucketLifecycleNotFound, BucketNameInvalid, BucketNotEmpty, BucketNotFound,
    BucketObjectLockConfigNotFound, BucketPolicyNotFound, BucketQuotaConfigNotFound,
    BucketQuotaExceeded, BucketRemoteAlreadyExists, BucketRemoteArnInvalid,
    BucketRemoteArnTypeInvalid, BucketRemoteDestinationNotFound, BucketRemoteIdenticalToSource,
    BucketRemoteLabelInUse, BucketRemoteRemoveDisallowed, BucketRemoteTargetNotFound,
    BucketRemoteTargetNotVersioned, BucketReplicationConfigNotFound,
    BucketReplicationSourceNotVersioned, BucketSSEConfigNotFound, BucketTaggingNotFound,
    DataMovementOverwriteErr, IncompleteBody, InsufficientReadQuorum, InsufficientWriteQuorum,
    InvalidArgument, InvalidObjectState, InvalidRange, InvalidUploadIDKeyCombination,
    InvalidVersionID, MethodNotAllowed, ObjectAlreadyExists, ObjectExistsAsDirectory,
    ObjectLocked, ObjectNameInvalid, ObjectNamePrefixAsSlash, ObjectNameTooLong, ObjectNotFound,
    ObjectTooLarge, ObjectTooSmall, PreConditionFailed, PrefixAccessDenied, RQErrType,
    RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES, RemoteTargetConnectionErr,
    ReplicationPermissionCheck, SignatureDoesNotMatch, SlowDown, StorageFull,
    TransitionStorageClassNotFound, UnsupportedMetadata, VersionNotFound,
    is_data_movement_over_write_err, is_data_movement_superseded, is_err_bucket_not_found,
    is_err_invalid_range, is_err_method_not_allowed, is_err_object_not_found,
    is_err_precondition_failed, is_err_read_quorum, is_err_signature_does_not_match,
    is_err_version_not_found, is_err_write_quorum, is_replication_permission_check,
    object_info_of_err, to_object_err, with_object_info,
};
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_errors::{
    is_sys_err_cross_device, is_sys_err_invalid_arg, is_sys_err_io, is_sys_err_is_dir,
    is_sys_err_no_space, is_sys_err_not_dir, is_sys_err_not_empty, is_sys_err_path_not_found,
    is_sys_err_too_long, is_sys_err_too_many_files, is_sys_err_too_many_symlinks, os_is_exist,
    os_is_not_exist, os_is_permission,
};
use crate::domain::types::erasure_errors::ErasureError;
use crate::domain::types::typed_errors::{PeerError, RequestError};
use crate::reloc::erasure::DataMovementError;
use s3lite_errkit::Shared;

pub(super) const DISK: &str = "disk";
