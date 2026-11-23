use super::BucketExists;
use super::BucketNotEmpty;
use super::BucketNotFound;
use super::DataMovementOverwriteErr;
use super::IncompleteBody;
use super::InsufficientWriteQuorum;
use super::MethodNotAllowed;
use super::ObjectExistsAsDirectory;
use super::ObjectNameInvalid;
use super::ObjectNotFound;
use super::ObjectTooLarge;
use super::ObjectTooSmall;
use super::PrefixAccessDenied;
use super::VersionNotFound;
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
use crate::cmd::object_api_errors::ObjectInfoError;
use crate::cmd::object_api_errors::object_err_builder::ObjectErrBuilder;
use crate::cmd::object_api_errors::object_err_rule::ObjectErrRule;
use crate::cmd::object_api_errors::constants::OBJECT_ERR_RULES;
use crate::cmd::object_api_errors::SignatureDoesNotMatch;
use crate::cmd::object_api_errors::StorageFull;
use crate::cmd::object_api_errors::SlowDown;
use crate::cmd::object_api_errors::InsufficientReadQuorum;
use crate::cmd::object_api_errors::InvalidRange;
use crate::cmd::object_api_errors::InvalidUploadID;
use crate::cmd::object_api_errors::SentinelWrap;
use crate::cmd::object_api_errors::MultipartChecksumError;
use crate::cmd::object_api_errors::PreConditionFailed;
use crate::cmd::object_api_errors::ReplicationPermissionCheck;

// ---- porting helpers (no Go counterpart) ----
// anyhow::Error -> &dyn std::error::Error, used for Go's `Unwrap() error`.
pub(super) fn anyhow_source(error: &Error) -> &(dyn std::error::Error + 'static) {
    let source: &(dyn std::error::Error + Send + Sync + 'static) = error.as_ref();
    source
}

// withObjectInfo attaches info to err (only when there is something to attach).
pub fn with_object_info(info: ObjectInfo, err: Error) -> Error {
    if info.name == "" || s3lite_errkit::find::<_, ObjectInfoError>(&err).is_some() {
        return err;
    }
    Error::new(ObjectInfoError { info: Box::new(info), err: err.into() })
}

// objectInfoOfErr returns the ObjectInfo that an object layer returned together with err, if any.
pub fn object_info_of_err(err: &Error) -> Option<ObjectInfo> {
    s3lite_errkit::find::<_, ObjectInfoError>(err).map(|error| (*error.info).clone())
}

fn object_err_rule(texts: impl IntoIterator<Item = String>, build: ObjectErrBuilder) -> ObjectErrRule {
    ObjectErrRule { texts: texts.into_iter().collect(), build }
}

// bucketParam - the bucket positional param, empty when it is not given.
fn bucket_param(parameters: &[&str]) -> String {
    parameters.first().map_or_else(String::new, |bucket| bucket.to_string())
}

// objectParam - the object positional param, empty when it is not given.
fn object_param(parameters: &[&str]) -> String {
    parameters.get(1).map_or_else(String::new, |object| decode_dir_object(object))
}

// versionParam - the third positional param (version or upload id), empty when it is not given.
fn version_param(parameters: &[&str]) -> String {
    parameters.get(2).map_or_else(String::new, |id| id.to_string())
}

fn insufficient_read_quorum_err(parameters: &[&str], oerr: &Error) -> Error {
    let mut api_err = InsufficientReadQuorum::default();
    api_err.bucket = bucket_param(parameters);
    api_err.object = object_param(parameters);
    if let Some(quorum_error) = s3lite_errkit::find::<_, InsufficientReadQuorum>(oerr) {
        api_err.type_ = quorum_error.type_;
    }
    Error::new(api_err)
}

// bucketErrRules - the storage errors of buckets and of a busy or full drive.
pub(super) fn bucket_err_rules() -> Vec<ObjectErrRule> {
    vec![
        object_err_rule([StorageError::VolumeNotFound.to_string()], |parameters, _| {
            param_err!(BucketNotFound, parameters, bucket = bucket_param)
        }),
        object_err_rule([StorageError::VolumeNotEmpty.to_string()], |parameters, _| {
            param_err!(BucketNotEmpty, parameters, bucket = bucket_param)
        }),
        object_err_rule([StorageError::VolumeExists.to_string()], |parameters, _| {
            param_err!(BucketExists, parameters, bucket = bucket_param)
        }),
        object_err_rule([StorageError::DiskFull.to_string()], |_, _| Error::new(StorageFull {})),
        object_err_rule([StorageError::TooManyOpenFiles.to_string()], |_, _| Error::new(SlowDown {})),
    ]
}

// objectErrRules - the storage and request errors of single objects, versions and uploads.
pub(super) fn object_err_rules() -> Vec<ObjectErrRule> {
    vec![
        object_err_rule([StorageError::FileAccessDenied.to_string()], |parameters, _| {
            param_err!(PrefixAccessDenied, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([StorageError::IsNotRegular.to_string()], |parameters, _| {
            param_err!(ObjectExistsAsDirectory, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([StorageError::FileVersionNotFound.to_string()], |parameters, _| {
            param_err!(VersionNotFound, parameters, bucket = bucket_param, object = object_param, version_id = version_param)
        }),
        object_err_rule([RequestError::MethodNotAllowed.to_string()], |parameters, _| {
            param_err!(MethodNotAllowed, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([StorageError::FileNotFound.to_string()], |parameters, _| {
            param_err!(ObjectNotFound, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([PeerError::UploadIDNotFound.to_string()], |parameters, _| {
            param_err!(InvalidUploadID, parameters, bucket = bucket_param, object = object_param, upload_id = version_param)
        }),
        object_err_rule([StorageError::FileNameTooLong.to_string()], |parameters, _| {
            param_err!(ObjectNameInvalid, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([RequestError::DataTooLarge.to_string()], |parameters, _| {
            param_err!(ObjectTooLarge, parameters, bucket = bucket_param, object = object_param)
        }),
        object_err_rule([RequestError::DataTooSmall.to_string()], |parameters, _| {
            param_err!(ObjectTooSmall, parameters, bucket = bucket_param, object = object_param)
        }),
    ]
}

// quorumErrRules - the quorum errors and the errors of a body that ended early.
pub(super) fn quorum_err_rules() -> Vec<ObjectErrRule> {
    vec![
        object_err_rule([ErasureError::ReadQuorum.to_string()], insufficient_read_quorum_err),
        object_err_rule(
            [ErasureError::WriteQuorum.to_string(), StorageError::CommitMetaMissing.to_string()],
            |parameters, _| param_err!(InsufficientWriteQuorum, parameters, bucket = bucket_param, object = object_param),
        ),
        object_err_rule(
            [
                s3lite_errkit::UNEXPECTED_EOF_TEXT.to_string(),
                s3lite_errkit::SHORT_WRITE_TEXT.to_string(),
                s3lite_ctx::CtxError::Canceled.to_string(),
                s3lite_ctx::CtxError::DeadlineExceeded.to_string(),
            ],
            |parameters, _| param_err!(IncompleteBody, parameters, bucket = bucket_param, object = object_param),
        ),
    ]
}

// Converts underlying storage error. Convenience function written to
// handle all cases where we have known types of errors returned by
// underlying storage layer.
pub fn to_object_err(oerr: Error, parameters: &[&str]) -> Error {
    // if oerr == nil { return nil } -> callers map over Option<Error>

    // Unwarp the error first
    let err_str = unwrap_all(&oerr).to_string();
    if s3lite_ctx::is_canceled(&oerr) {
        return anyhow::Error::from(s3lite_ctx::CtxError::Canceled);
    }

    // switch err.Error() {
    match OBJECT_ERR_RULES.iter().find(|rule| rule.texts.contains(&err_str)) {
        Some(rule) => (rule.build)(parameters, &oerr),
        None => oerr,
    }
}

// completeMultipartChecksumMismatch reports an object checksum mismatch
// detected while completing a multipart upload. It is distinct from
// hash.ChecksumMismatch because AWS maps completion failures to BadDigest,
// while streaming PutObject and UploadPart failures keep using
// XAmzContentChecksumMismatch.
pub fn complete_multipart_checksum_mismatch(algorithm: &str) -> Error {
    let mut description = "The checksum you specified did not match the calculated checksum.".to_string();
    if algorithm != "" {
        description = format!("The {} you specified did not match the calculated checksum.", algorithm);
    }
    // fmt.Errorf("%w: %s", MultipartChecksumError::CompleteMultipartChecksumMismatch, description): the sentinel stays reachable (errors.Is)
    anyhow::Error::new(SentinelWrap { msg: format!("{}: {}", MultipartChecksumError::CompleteMultipartChecksumMismatch, description), err: anyhow::Error::new(MultipartChecksumError::CompleteMultipartChecksumMismatch) })
}

// completeMultipartChecksumTypeMismatch reports an explicit checksum type that
// differs from the type selected when the multipart upload was initiated.
pub fn complete_multipart_checksum_type_mismatch(provided_type: &str, expected_type: &str) -> Error {
    let description = format!("The checksum type {} does not match the multipart upload checksum type {}.", provided_type, expected_type);
    // fmt.Errorf("%w: %s", MultipartChecksumError::CompleteMultipartChecksumTypeMismatch, description): the sentinel stays reachable (errors.Is)
    anyhow::Error::new(SentinelWrap { msg: format!("{}: {}", MultipartChecksumError::CompleteMultipartChecksumTypeMismatch, description), err: anyhow::Error::new(MultipartChecksumError::CompleteMultipartChecksumTypeMismatch) })
}

// missingPartChecksum reports a part whose checksum is absent from a
// composite CompleteMultipartUpload request.
pub fn missing_part_checksum(algorithm: &str, part_number: i32) -> Error {
    let description = format!(
        "The upload was created using a {} checksum. The complete request must include the checksum for each part. It was missing for part {} in the request.",
        algorithm.to_lowercase(),
        part_number
    );
    // fmt.Errorf("%w: %s", MultipartChecksumError::MissingPartChecksum, description): the sentinel stays reachable (errors.Is)
    anyhow::Error::new(SentinelWrap { msg: format!("{}: {}", MultipartChecksumError::MissingPartChecksum, description), err: anyhow::Error::new(MultipartChecksumError::MissingPartChecksum) })
}

// isErrBucketNotFound - Check if error type is BucketNotFound.
pub fn is_err_bucket_not_found(err: &Error) -> bool {
    if s3lite_errkit::has(err, &StorageError::VolumeNotFound) {
        return true;
    }

    s3lite_errkit::find::<_, BucketNotFound>(err).is_some()
}

// isErrReadQuorum check if the error type is InsufficientReadQuorum
pub fn is_err_read_quorum(err: &Error) -> bool {
    s3lite_errkit::find::<_, InsufficientReadQuorum>(err).is_some()
}

// isErrWriteQuorum check if the error type is InsufficientWriteQuorum
pub fn is_err_write_quorum(err: &Error) -> bool {
    s3lite_errkit::find::<_, InsufficientWriteQuorum>(err).is_some()
}

// isErrObjectNotFound - Check if error type is ObjectNotFound.
pub fn is_err_object_not_found(err: &Error) -> bool {
    if s3lite_errkit::has(err, &StorageError::FileNotFound) {
        return true;
    }

    s3lite_errkit::find::<_, ObjectNotFound>(err).is_some()
}

// isErrVersionNotFound - Check if error type is VersionNotFound.
pub fn is_err_version_not_found(err: &Error) -> bool {
    if s3lite_errkit::has(err, &StorageError::FileVersionNotFound) {
        return true;
    }

    s3lite_errkit::find::<_, VersionNotFound>(err).is_some()
}

// isErrSignatureDoesNotMatch - Check if error type is SignatureDoesNotMatch.
pub fn is_err_signature_does_not_match(err: &Error) -> bool {
    s3lite_errkit::find::<_, SignatureDoesNotMatch>(err).is_some()
}

pub fn is_err_precondition_failed(err: &Error) -> bool {
    s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some()
}

// isErrMethodNotAllowed - Check if error type is MethodNotAllowed.
pub fn is_err_method_not_allowed(err: &Error) -> bool {
    s3lite_errkit::find::<_, MethodNotAllowed>(err).is_some()
}

pub fn is_err_invalid_range(err: &Error) -> bool {
    if s3lite_errkit::has(err, &RequestError::InvalidRange) {
        return true;
    }
    s3lite_errkit::find::<_, InvalidRange>(&err).is_some()
}

pub fn is_replication_permission_check(err: &Error) -> bool {
    s3lite_errkit::find::<_, ReplicationPermissionCheck>(&err).is_some()
}

pub fn is_data_movement_over_write_err(err: &Error) -> bool {
    s3lite_errkit::find::<_, DataMovementOverwriteErr>(err).is_some()
}

// isDataMovementSuperseded reports a version that was not moved because
// another pool already holds a newer copy, which reads return. The source copy
// is a stale duplicate: the move is complete, and the source may be removed.
pub fn is_data_movement_superseded(err: &Error) -> bool {
    match s3lite_errkit::find::<_, DataMovementOverwriteErr>(err) {
        Some(de) => de.err.as_ref().map(|error| s3lite_errkit::has(error, &DataMovementError::DataMovementSuperseded)).unwrap_or(false),
        None => false,
    }
}
