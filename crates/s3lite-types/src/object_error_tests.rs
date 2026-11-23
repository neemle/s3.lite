//! The messages and the identity of the object layer errors, and the byte ranges of a request.
use crate::cmd::AllAccessDisabled;
use crate::cmd::BucketAlreadyExists;
use crate::cmd::BucketAlreadyOwnedByYou;
use crate::cmd::BucketExists;
use crate::cmd::BucketLifecycleNotFound;
use crate::cmd::BucketNameInvalid;
use crate::cmd::BucketNotEmpty;
use crate::cmd::BucketNotFound;
use crate::cmd::BucketObjectLockConfigNotFound;
use crate::cmd::BucketPolicyNotFound;
use crate::cmd::BucketQuotaConfigNotFound;
use crate::cmd::BucketQuotaExceeded;
use crate::cmd::BucketRemoteAlreadyExists;
use crate::cmd::BucketRemoteArnInvalid;
use crate::cmd::BucketRemoteArnTypeInvalid;
use crate::cmd::BucketRemoteDestinationNotFound;
use crate::cmd::BucketRemoteLabelInUse;
use crate::cmd::BucketRemoteRemoveDisallowed;
use crate::cmd::BucketRemoteTargetNotFound;
use crate::cmd::BucketRemoteTargetNotVersioned;
use crate::cmd::BucketReplicationConfigNotFound;
use crate::cmd::BucketReplicationSourceNotVersioned;
use crate::cmd::BucketSSEConfigNotFound;
use crate::cmd::BucketTaggingNotFound;
use crate::cmd::DataMovementOverwriteErr;
use crate::cmd::IncompleteBody;
use crate::cmd::InvalidArgument;
use crate::cmd::InvalidObjectState;
use crate::cmd::InvalidVersionID;
use crate::cmd::MethodNotAllowed;
use crate::cmd::ObjectAlreadyExists;
use crate::cmd::ObjectExistsAsDirectory;
use crate::cmd::ObjectLocked;
use crate::cmd::ObjectNameInvalid;
use crate::cmd::ObjectNamePrefixAsSlash;
use crate::cmd::ObjectNameTooLong;
use crate::cmd::ObjectNotFound;
use crate::cmd::ObjectTooLarge;
use crate::cmd::ObjectTooSmall;
use crate::cmd::PrefixAccessDenied;
use crate::cmd::TransitionStorageClassNotFound;
use crate::cmd::VersionNotFound;
use crate::cmd::httprange::{HTTPRangeSpec, HTTPRangeSpecMethods, parse_request_range_spec};
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::object_api_errors::{
    BucketRemoteIdenticalToSource, InsufficientReadQuorum, InsufficientWriteQuorum, InvalidRange,
    InvalidUploadIDKeyCombination, PreConditionFailed, RQErrType, RQ_INCONSISTENT_META,
    RQ_INSUFFICIENT_ONLINE_DRIVES, RemoteTargetConnectionErr, ReplicationPermissionCheck,
    SignatureDoesNotMatch, SlowDown, StorageFull, UnsupportedMetadata,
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
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::domain::types::erasure_errors::ErasureError;
use crate::domain::types::typed_errors::{PeerError, RequestError};
use crate::reloc::erasure::DataMovementError;
use s3lite_errkit::Shared;

macro_rules! says {
    ($name:ident, $text:expr) => {
        assert_eq!($name { bucket: "bucket".into(), object: "object".into(), version_id: "version".into(), err: None }.to_string(), $text)
    };
}

#[test]
fn the_object_errors_name_what_they_refused_1() {
    says!(InsufficientWriteQuorum, "Storage resources are insufficient for the write operation bucket/object");
    says!(BucketNotFound, "Bucket not found: bucket");
    says!(BucketAlreadyExists, "The requested bucket name is not available. The bucket namespace is shared by all users of the system. Please select a different name and try again.");
    says!(BucketAlreadyOwnedByYou, "Bucket already owned by you: bucket");
    says!(BucketNotEmpty, "Bucket not empty: bucket");
    says!(InvalidVersionID, "Invalid version id: bucket/object(version)");
    says!(VersionNotFound, "Version not found: bucket/object(version)");
    says!(ObjectNotFound, "Object not found: bucket/object");
}

#[test]
fn the_object_errors_name_what_they_refused_2() {
    says!(MethodNotAllowed, "Method not allowed: bucket/object");
    says!(ObjectLocked, "Object is WORM protected and cannot be overwritten: bucket/object(version)");
    says!(ObjectAlreadyExists, "Object: bucket/object already exists");
    says!(ObjectExistsAsDirectory, "Object exists on : bucket as directory object");
    says!(PrefixAccessDenied, "Prefix access is denied: bucket/object");
    says!(BucketExists, "Bucket exists: bucket");
    says!(BucketPolicyNotFound, "No bucket policy configuration found for bucket: bucket");
    says!(BucketLifecycleNotFound, "No bucket lifecycle configuration found for bucket : bucket");
}

#[test]
fn the_object_errors_name_what_they_refused_3() {
    says!(BucketSSEConfigNotFound, "No bucket encryption configuration found for bucket: bucket");
    says!(BucketTaggingNotFound, "No bucket tags found for bucket: bucket");
    says!(BucketObjectLockConfigNotFound, "No bucket object lock configuration found for bucket: bucket");
    says!(BucketQuotaConfigNotFound, "No quota config found for bucket : bucket");
    says!(BucketQuotaExceeded, "Bucket quota exceeded for bucket: bucket");
    says!(BucketReplicationConfigNotFound, "The replication configuration was not found: bucket");
    says!(BucketRemoteDestinationNotFound, "Destination bucket does not exist: bucket");
    says!(BucketRemoteTargetNotFound, "Remote target not found: bucket");
}

#[test]
fn the_object_errors_name_what_they_refused_4() {
    says!(BucketRemoteAlreadyExists, "Remote already exists for this bucket: bucket");
    says!(BucketRemoteLabelInUse, "Remote with this label already exists for this bucket: bucket");
    says!(BucketRemoteArnTypeInvalid, "Remote ARN type not valid: bucket");
    says!(BucketRemoteArnInvalid, "Remote ARN has invalid format: bucket");
    says!(BucketRemoteRemoveDisallowed, "Replication configuration exists with this ARN:bucket");
    says!(BucketRemoteTargetNotVersioned, "Remote target does not have versioning enabled: bucket");
    says!(BucketReplicationSourceNotVersioned, "Replication source does not have versioning enabled: bucket");
    says!(TransitionStorageClassNotFound, "Transition storage class not found ");
}

#[test]
fn the_object_errors_name_what_they_refused_5() {
    says!(InvalidObjectState, "The operation is not valid for the current state of the object bucket/object(version)");
    says!(BucketNameInvalid, "Bucket name invalid: bucket");
    says!(ObjectNameInvalid, "Object name invalid: bucket/object");
    says!(ObjectNameTooLong, "Object name too long: bucket/object");
    says!(ObjectNamePrefixAsSlash, "Object name contains forward slash as prefix: bucket/object");
    says!(AllAccessDisabled, "All access to this object has been disabled");
    says!(IncompleteBody, "bucket/object has incomplete body");
    says!(ObjectTooLarge, "size of the object greater than what is allowed(5G)");
}

#[test]
fn the_object_errors_name_what_they_refused_6() {
    says!(ObjectTooSmall, "size of the object less than what is expected");
}

const DISK: &str = "disk";

fn converted(error: impl std::error::Error + Send + Sync + 'static) -> String {
    to_object_err(anyhow::Error::new(error), &["bucket", "object", "version"]).to_string()
}

#[test]
fn a_storage_error_of_a_bucket_becomes_the_error_of_the_bucket() {
    assert_eq!(converted(StorageError::VolumeNotFound), "Bucket not found: bucket");
    assert_eq!(converted(StorageError::VolumeNotEmpty), "Bucket not empty: bucket");
    assert_eq!(converted(StorageError::VolumeExists), "Bucket exists: bucket");
    assert_eq!(converted(StorageError::DiskFull), StorageFull {}.to_string());
    assert_eq!(converted(StorageError::TooManyOpenFiles), SlowDown {}.to_string());
}

#[test]
fn a_storage_error_of_an_object_becomes_the_error_of_the_object() {
    assert_eq!(converted(StorageError::FileAccessDenied), "Prefix access is denied: bucket/object");
    assert_eq!(converted(StorageError::IsNotRegular), "Object exists on : bucket as directory object");
    assert_eq!(converted(StorageError::FileVersionNotFound), "Version not found: bucket/object(version)");
    assert_eq!(converted(StorageError::FileNotFound), "Object not found: bucket/object");
    assert_eq!(converted(StorageError::FileNameTooLong), "Object name invalid: bucket/object");
    assert_eq!(converted(PeerError::UploadIDNotFound), "Invalid upload id version");
}

#[test]
fn a_request_error_of_an_object_becomes_the_error_of_the_object() {
    assert_eq!(converted(RequestError::MethodNotAllowed), "Method not allowed: bucket/object");
    assert_eq!(converted(RequestError::DataTooLarge), "size of the object greater than what is allowed(5G)");
    assert_eq!(converted(RequestError::DataTooSmall), "size of the object less than what is expected");
}

#[test]
fn a_quorum_or_a_short_body_becomes_the_error_of_the_object() {
    assert_eq!(converted(ErasureError::WriteQuorum), "Storage resources are insufficient for the write operation bucket/object");
    assert_eq!(converted(StorageError::CommitMetaMissing), "Storage resources are insufficient for the write operation bucket/object");
    assert_eq!(converted(ErasureError::ReadQuorum), "Storage resources are insufficient for the read operation bucket/object");
    assert_eq!(converted(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, s3lite_errkit::UNEXPECTED_EOF_TEXT)), "bucket/object has incomplete body");
    assert_eq!(converted(s3lite_ctx::CtxError::DeadlineExceeded), "bucket/object has incomplete body");
}

#[test]
fn a_canceled_request_stays_canceled_and_an_unknown_error_is_left_alone() {
    let canceled = to_object_err(anyhow::Error::new(s3lite_ctx::CtxError::Canceled), &["bucket"]);
    assert!(s3lite_ctx::is_canceled(&canceled));
    assert_eq!(converted(StorageError::FileCorrupt), StorageError::FileCorrupt.to_string());
    assert_eq!(to_object_err(anyhow::anyhow!("other"), &[]).to_string(), "other");
}

#[test]
fn the_parameters_of_a_conversion_may_be_missing_and_a_read_quorum_keeps_its_reason() {
    assert_eq!(to_object_err(anyhow::Error::new(StorageError::VolumeNotFound), &[]).to_string(), "Bucket not found: ");
    let quorum = InsufficientReadQuorum { type_: RQ_INCONSISTENT_META, ..Default::default() };
    let converted = to_object_err(anyhow::Error::new(quorum), &["bucket"]);
    assert_eq!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&converted).unwrap().type_.string(), "InconsistentMeta");
    assert_eq!(RQ_INSUFFICIENT_ONLINE_DRIVES.to_string(), "InsufficientOnlineDrives");
    assert_eq!(RQErrType(0).string(), "Unknown");
}

#[test]
fn the_kind_of_an_object_error_is_found_through_its_wrapping() {
    let wrapped = |error: anyhow::Error| error.context("while serving");
    assert!(is_err_bucket_not_found(&wrapped(StorageError::VolumeNotFound.into())));
    assert!(is_err_bucket_not_found(&BucketNotFound::default().into()));
    assert!(is_err_object_not_found(&wrapped(StorageError::FileNotFound.into())));
    assert!(is_err_object_not_found(&ObjectNotFound::default().into()));
    assert!(is_err_version_not_found(&StorageError::FileVersionNotFound.into()));
    assert!(is_err_version_not_found(&VersionNotFound::default().into()));
}

#[test]
fn the_quorum_and_signature_errors_are_told_apart() {
    let other = anyhow::anyhow!("other");
    assert!(is_err_read_quorum(&InsufficientReadQuorum::default().into()));
    assert!(is_err_write_quorum(&InsufficientWriteQuorum::default().into()));
    assert!(!is_err_read_quorum(&other));
    assert!(!is_err_write_quorum(&other));
    assert!(is_err_signature_does_not_match(&SignatureDoesNotMatch {}.into()));
    assert!(!is_err_signature_does_not_match(&other));
}

#[test]
fn the_remaining_object_error_kinds_are_told_apart() {
    assert!(is_err_precondition_failed(&PreConditionFailed {}.into()));
    assert!(!is_err_precondition_failed(&anyhow::anyhow!("other")));
    assert!(is_err_method_not_allowed(&MethodNotAllowed::default().into()));
    assert!(is_err_invalid_range(&RequestError::InvalidRange.into()));
    assert!(is_err_invalid_range(&InvalidRange { offset_begin: 1, offset_end: 2, resource_size: 1 }.into()));
    assert!(!is_err_invalid_range(&anyhow::anyhow!("other")));
    assert!(is_replication_permission_check(&ReplicationPermissionCheck {}.into()));
    assert!(is_data_movement_over_write_err(&DataMovementOverwriteErr::default().into()));
}

#[test]
fn the_errors_without_fields_say_what_they_are() {
    assert_eq!(PreConditionFailed {}.to_string(), "At least one of the pre-conditions you specified did not hold");
    assert_eq!(UnsupportedMetadata {}.to_string(), "Unsupported headers in Metadata");
    assert_eq!(ReplicationPermissionCheck {}.to_string(), "Replication permission validation requests cannot be completed");
}

#[test]
fn a_data_movement_error_tells_whether_the_other_pool_holds_a_newer_copy() {
    let overwrite = DataMovementOverwriteErr { bucket: "b".into(), object: "o".into(), ..Default::default() };
    assert_eq!(overwrite.to_string(), "invalid data movement operation, source and destination pool are the same for bucket=b object=o");
    let versioned = DataMovementOverwriteErr { version_id: "v".into(), ..overwrite.clone() };
    assert!(versioned.to_string().ends_with("bucket=b object=o version-id=v"));
    assert!(!is_data_movement_superseded(&versioned.into()));
    let superseded = DataMovementOverwriteErr { err: Some(Shared::new(DataMovementError::DataMovementSuperseded.into())), ..overwrite };
    assert_eq!(superseded.to_string(), "data movement skipped, another pool holds a newer copy of bucket=b object=o");
    assert!(is_data_movement_superseded(&superseded.into()));
    assert!(!is_data_movement_superseded(&anyhow::anyhow!("other")));
}

#[test]
fn an_invalid_argument_tells_its_cause_when_it_has_one() {
    let plain = InvalidArgument { bucket: "b".into(), object: "o".into(), ..Default::default() };
    assert_eq!(plain.to_string(), "Invalid arguments provided for b/o");
    let caused = InvalidArgument { err: Some(Shared::new(anyhow::anyhow!(DISK))), ..plain };
    assert_eq!(caused.to_string(), "Invalid arguments provided for b/o: (disk)");
}

#[test]
fn only_the_write_quorum_error_exposes_its_cause_and_identity_ignores_the_cause() {
    let quorum = InsufficientWriteQuorum { err: Some(Shared::new(anyhow::anyhow!(DISK))), ..Default::default() };
    assert_eq!(std::error::Error::source(&quorum).unwrap().to_string(), DISK);
    let exists = BucketExists { bucket: "b".into(), err: Some(Shared::new(anyhow::anyhow!(DISK))), ..Default::default() };
    assert!(std::error::Error::source(&exists).is_none());
    assert_eq!(exists, BucketExists { bucket: "b".into(), ..Default::default() });
    assert_ne!(exists, BucketExists::default());
}

#[test]
fn an_object_info_travels_with_the_error_of_a_delete_marker() {
    let info = ObjectInfo { name: "marker".into(), ..Default::default() };
    let error = with_object_info(info, anyhow::Error::new(StorageError::FileNotFound));
    assert_eq!(error.to_string(), StorageError::FileNotFound.to_string());
    assert_eq!(object_info_of_err(&error).unwrap().name, "marker");
    let again = with_object_info(ObjectInfo { name: "other".into(), ..Default::default() }, error);
    assert_eq!(object_info_of_err(&again).unwrap().name, "marker", "the first info stays");
    assert!(object_info_of_err(&anyhow::anyhow!("plain")).is_none());
    let nameless = with_object_info(ObjectInfo::default(), anyhow::anyhow!("plain"));
    assert!(object_info_of_err(&nameless).is_none());
}

#[test]
fn the_errors_with_their_own_fields_print_them() {
    assert_eq!(InvalidUploadIDKeyCombination { upload_id_marker: "u".into(), key_marker: "k".into() }.to_string(), "Invalid combination of uploadID marker 'u' and marker 'k'");
    assert_eq!(BucketRemoteIdenticalToSource { endpoint: "e".into(), ..Default::default() }.to_string(), "Remote service endpoint e is self referential to current cluster");
    let offline = RemoteTargetConnectionErr { bucket: "b".into(), access_key: "k".into(), err: Some(Shared::new(anyhow::anyhow!(DISK))), ..Default::default() };
    assert_eq!(offline.to_string(), "Remote service endpoint offline, target bucket: b or remote service credentials: k invalid \n\tdisk");
    let unreachable = RemoteTargetConnectionErr { endpoint: "e".into(), ..Default::default() };
    assert_eq!(unreachable.to_string(), "Remote service endpoint e not available\n\t");
    assert_eq!(InvalidRange { offset_begin: 5, offset_end: 9, resource_size: 3 }.to_string(), "The requested range 'bytes=5-9' is not satisfiable");
}

fn range(is_suffix_length: bool, start: i64, end: i64) -> Option<HTTPRangeSpec> {
    Some(HTTPRangeSpec { is_suffix_length, start, end })
}

#[test]
fn the_length_of_a_range_depends_on_the_resource() {
    assert_eq!(None::<HTTPRangeSpec>.get_length(50).unwrap(), 50, "no range is the whole resource");
    assert_eq!(range(false, 10, 19).get_length(50).unwrap(), 10);
    assert_eq!(range(false, 10, 99).get_length(50).unwrap(), 40, "the end is cut at the resource");
    assert_eq!(range(false, 10, -1).get_length(50).unwrap(), 40, "an open end reaches the end of the resource");
    assert_eq!(range(true, -30, -1).get_length(50).unwrap(), 30);
    assert_eq!(range(true, -80, -1).get_length(50).unwrap(), 50, "a suffix longer than the resource is the resource");
    assert_eq!(range(false, 10, 19).get_length(-1).unwrap_err().to_string(), "Resource size cannot be negative");
    assert_eq!(range(false, 50, 60).get_length(50).unwrap_err().to_string(), "The requested range 'bytes=50-60' is not satisfiable");
    assert_eq!(range(false, 1, -2).get_length(50).unwrap_err().to_string(), "Unexpected range specification case");
}

#[test]
fn the_offset_and_the_text_of_a_range_follow_its_length() {
    assert_eq!(None::<HTTPRangeSpec>.get_offset_length(50).unwrap(), (0, 50));
    assert_eq!(range(false, 10, 19).get_offset_length(50).unwrap(), (10, 10));
    assert_eq!(range(true, -30, -1).get_offset_length(50).unwrap(), (20, 30));
    assert_eq!(range(true, -80, -1).get_offset_length(50).unwrap(), (0, 50));
    assert!(range(false, 60, 70).get_offset_length(50).is_err());
    assert_eq!(None::<HTTPRangeSpec>.string(50), "");
    assert_eq!(range(false, 10, 19).string(50), "10-19");
    assert_eq!(range(false, 60, 70).string(50), "", "an unsatisfiable range has no text");
}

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
