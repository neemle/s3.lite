//! The conversion of operating system errors to storage errors, the object errors that carry no fields of the bucket, and
//! the tuple codecs of the storage options that leave a field out.
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::object_api_errors::{
    BackendDown, BucketRemoteIdenticalToSource, GenericError, InsufficientWriteQuorum, InvalidPart,
    MalformedUploadID, MultipartChecksumError, NotImplemented, ObjectInfoError, OperationTimedOut,
    PartTooBig, PartTooSmall, SignatureDoesNotMatch, complete_multipart_checksum_mismatch,
    complete_multipart_checksum_type_mismatch, missing_part_checksum, with_object_info,
};
use crate::cmd::storage_datatypes::{DeleteOptions, DiskMetrics};
use crate::cmd::storage_errors::{StorageError, os_err_to_file_err};
use crate::cmd::xl_storage_errors::is_sys_err_path_not_found;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::codec_check_tests::codec;
use crate::domain::types::AccElem;
use crate::reloc::misc::RenameError;
use s3lite_errkit::Shared;

fn errno(code: i32) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::from_raw_os_error(code))
}

fn file_error(error: anyhow::Error) -> String {
    os_err_to_file_err(Some(error)).expect("an error stays an error").to_string()
}

#[test]
fn a_file_system_error_becomes_the_storage_error_the_object_layer_understands() {
    assert!(os_err_to_file_err(None::<anyhow::Error>).is_none());
    let expectations = [
        (libc::ENOENT, StorageError::FileNotFound),
        (libc::ENOTDIR, StorageError::FileNotFound),
        (libc::EISDIR, StorageError::FileNotFound),
        (libc::EINVAL, StorageError::FileNotFound),
        (libc::EACCES, StorageError::FileAccessDenied),
        (libc::EROFS, StorageError::FileAccessDenied),
        (libc::EMFILE, StorageError::TooManyOpenFiles),
        (libc::ENFILE, StorageError::TooManyOpenFiles),
        (libc::EIO, StorageError::FaultyDisk),
        (libc::ENOSPC, StorageError::DiskFull),
    ];
    for (code, expected) in expectations {
        assert_eq!(file_error(errno(code)), expected.to_string(), "errno {code}");
        assert_eq!(file_error(errno(code).context("while serving")), expected.to_string(), "errno {code} wrapped");
    }
}

#[test]
fn an_error_that_is_no_file_system_error_is_left_alone() {
    assert_eq!(file_error(anyhow::anyhow!("something else")), "something else");
    assert_eq!(file_error(errno(libc::EBADF)), errno(libc::EBADF).to_string());
}

#[test]
fn a_rename_error_is_not_a_path_error_even_though_it_carries_an_errno() {
    let rename = anyhow::Error::new(RenameError { from: "a".into(), to: "b".into(), source: std::io::Error::from_raw_os_error(libc::ENOENT) });
    assert!(!is_sys_err_path_not_found(&rename));
    assert!(is_sys_err_path_not_found(&errno(libc::ENOENT)));
}

// ---- errors with their own fields ----

#[test]
fn the_multipart_and_transport_errors_say_what_they_refused() {
    assert_eq!(OperationTimedOut {}.to_string(), "Operation timed out");
    assert_eq!(MalformedUploadID { upload_id: "u1".into() }.to_string(), "Malformed upload id u1");
    assert_eq!(
        InvalidPart { part_number: 3, exp_e_tag: "want".into(), got_e_tag: "got".into() }.to_string(),
        "Specified part could not be found. PartNumber 3, Expected want, got got"
    );
    assert_eq!(PartTooSmall { part_number: 2, ..Default::default() }.to_string(), "Part size for 2 should be at least 5MB");
    assert_eq!(PartTooBig {}.to_string(), "Part size bigger than the allowed limit");
    assert_eq!(BackendDown { err: "network is down".into() }.to_string(), "network is down");
    assert_eq!(NotImplemented { message: "no tags yet".into() }.to_string(), "no tags yet");
    assert_eq!(
        SignatureDoesNotMatch {}.to_string(),
        "The request signature we calculated does not match the signature you provided. Check your key and signing method."
    );
}

#[test]
fn a_remote_target_that_is_the_source_names_its_endpoint() {
    let error = BucketRemoteIdenticalToSource { endpoint: "https://self:9000".into(), generic_error: GenericError { bucket: "photos".into(), ..Default::default() } };
    assert_eq!(error.to_string(), "Remote service endpoint https://self:9000 is self referential to current cluster");
    assert_eq!(error.bucket, "photos", "the generic error it embeds is reachable through the error");
}

#[test]
fn a_completion_checksum_error_names_the_algorithm_and_keeps_the_sentinel_where_there_is_one() {
    assert_eq!(
        complete_multipart_checksum_mismatch("").to_string(),
        "complete multipart checksum mismatch: The checksum you specified did not match the calculated checksum."
    );
    assert_eq!(
        complete_multipart_checksum_mismatch("CRC32").to_string(),
        "complete multipart checksum mismatch: The CRC32 you specified did not match the calculated checksum."
    );

    let type_mismatch = complete_multipart_checksum_type_mismatch("COMPOSITE", "FULL_OBJECT");
    assert_eq!(
        type_mismatch.to_string(),
        "complete multipart checksum type mismatch: The checksum type COMPOSITE does not match the multipart upload checksum type FULL_OBJECT."
    );
    assert!(s3lite_errkit::has(&type_mismatch, &MultipartChecksumError::CompleteMultipartChecksumTypeMismatch));

    let missing = missing_part_checksum("SHA256", 4);
    assert_eq!(
        missing.to_string(),
        "missing multipart part checksum: The upload was created using a sha256 checksum. The complete request must include the checksum for each part. It was missing for part 4 in the request."
    );
    assert!(s3lite_errkit::has(&missing, &MultipartChecksumError::MissingPartChecksum));
    assert!(!s3lite_errkit::has(&missing, &MultipartChecksumError::CompleteMultipartChecksumTypeMismatch));
}

#[test]
fn the_error_of_a_delete_marker_prints_and_unwraps_like_the_error_it_carries() {
    let info = ObjectInfo { name: "marker".into(), ..Default::default() };
    let error = with_object_info(info, anyhow::Error::new(StorageError::FileNotFound));
    let wrapper = error.downcast_ref::<ObjectInfoError>().expect("the info rides on the error");
    assert_eq!(wrapper.to_string(), StorageError::FileNotFound.to_string());
    let source = std::error::Error::source(wrapper).expect("the original error");
    assert_eq!(source.to_string(), StorageError::FileNotFound.to_string());
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "the original error stays reachable");
    assert!(with_object_info(ObjectInfo::default(), anyhow::anyhow!("x")).downcast_ref::<ObjectInfoError>().is_none(), "no name, nothing to attach");
}

#[test]
fn a_write_quorum_error_is_the_same_failure_whatever_its_cause() {
    let quorum = |cause: &str| InsufficientWriteQuorum { bucket: "b".into(), object: "o".into(), err: Some(Shared::new(anyhow::anyhow!(cause.to_string()))), ..Default::default() };
    assert_eq!(quorum("disk a"), quorum("disk b"));
    assert_ne!(quorum("disk a"), InsufficientWriteQuorum::default());
}

// ---- tuple codecs that leave a field out ----

codec!(delete_options_without_an_old_data_dir, DeleteOptions, DeleteOptions { recursive: true, immediate: true, undo_write: true, ..Default::default() });

codec!(disk_metrics, DiskMetrics, DiskMetrics {
    last_minute: std::collections::HashMap::from([("PutObject".to_string(), AccElem { total: 5, size: 6, n: 7 })]),
    api_calls: std::collections::HashMap::from([("PutObject".to_string(), 3)]),
    total_waiting: 2,
    total_errors_availability: 1,
    total_errors_timeout: 2,
    total_writes: 3,
    total_deletes: 4,
});
