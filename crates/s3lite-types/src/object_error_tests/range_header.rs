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
use crate::object_error_tests::object_error::range;

#[test]
fn the_range_header_is_written_from_the_range() {
    assert_eq!(None::<HTTPRangeSpec>.to_header().unwrap(), "");
    assert_eq!(range(false, 1, 10).to_header().unwrap(), "bytes=1-10");
    assert_eq!(range(false, 10, -1).to_header().unwrap(), "bytes=10-");
    assert_eq!(range(true, -30, -1).to_header().unwrap(), "bytes=-30");
    assert_eq!(range(false, 10, 1).to_header().unwrap_err().to_string(), RequestError::InvalidRange.to_string());
    assert_eq!(range(false, -5, -1).to_header().unwrap_err().to_string(), "does not have valid range value");
}

#[test]
fn a_range_header_is_parsed_into_a_range() {
    assert_eq!(parse_request_range_spec("bytes=1-10").unwrap(), HTTPRangeSpec { is_suffix_length: false, start: 1, end: 10 });
    assert_eq!(parse_request_range_spec("bytes=10-").unwrap(), HTTPRangeSpec { is_suffix_length: false, start: 10, end: -1 });
    assert_eq!(parse_request_range_spec("bytes=-30").unwrap(), HTTPRangeSpec { is_suffix_length: true, start: -30, end: -1 });
    for header in ["bytes=10-1", "bytes=-0"] {
        assert_eq!(parse_request_range_spec(header).unwrap_err().to_string(), RequestError::InvalidRange.to_string(), "{header}");
    }
}

#[test]
fn a_range_header_that_is_malformed_names_the_problem() {
    let messages = [
        ("1-10", "'1-10' does not start with 'bytes='"),
        ("bytes=8", "'bytes=8' does not have a valid range value"),
        ("bytes=-", "'bytes=-' does not have valid range value"),
        ("bytes=+1-5", "Byte position ('+1') must not have a sign"),
        ("bytes=a-5", "'bytes=a-5' does not have a valid first byte position value"),
        ("bytes=1-b", "'bytes=1-b' does not have a valid last byte position value"),
        ("bytes=--5", "Last byte position is negative ('-5')"),
    ];
    for (header, message) in messages {
        assert_eq!(parse_request_range_spec(header).unwrap_err().to_string(), message, "{header}");
    }
}

fn errno(code: i32) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::from_raw_os_error(code))
}

#[test]
fn a_system_error_is_told_by_its_errno_through_any_wrapping() {
    let checks: [(i32, fn(&anyhow::Error) -> bool); 10] = [
        (libc::ENOSPC, is_sys_err_no_space),
        (libc::EINVAL, is_sys_err_invalid_arg),
        (libc::EIO, is_sys_err_io),
        (libc::EISDIR, is_sys_err_is_dir),
        (libc::ENOTDIR, is_sys_err_not_dir),
        (libc::ENAMETOOLONG, is_sys_err_too_long),
        (libc::ELOOP, is_sys_err_too_many_symlinks),
        (libc::ENOTEMPTY, is_sys_err_not_empty),
        (libc::EXDEV, is_sys_err_cross_device),
        (libc::ENOENT, is_sys_err_path_not_found),
    ];
    for (code, check) in checks {
        assert!(check(&errno(code)), "{code}");
        assert!(check(&errno(code).context("while serving")), "{code} wrapped");
        assert!(!check(&errno(libc::EBADF)), "{code} is not EBADF");
    }
}

#[test]
fn too_many_files_is_the_process_or_the_system_limit() {
    assert!(is_sys_err_too_many_files(&errno(libc::EMFILE)));
    assert!(is_sys_err_too_many_files(&errno(libc::ENFILE)));
    assert!(!is_sys_err_too_many_files(&errno(libc::EIO)));
}

#[test]
fn the_os_questions_are_answered_by_the_kind_of_the_error() {
    let kind = |kind: std::io::ErrorKind| anyhow::Error::new(std::io::Error::from(kind));
    assert!(os_is_not_exist(&kind(std::io::ErrorKind::NotFound)) && !os_is_not_exist(&errno(libc::EIO)));
    assert!(os_is_exist(&kind(std::io::ErrorKind::AlreadyExists)) && !os_is_exist(&errno(libc::EIO)));
    assert!(os_is_permission(&kind(std::io::ErrorKind::PermissionDenied)));
    assert!(os_is_permission(&errno(libc::EROFS)), "a read only file system refuses like a permission");
    assert!(!os_is_permission(&errno(libc::EIO)));
}
