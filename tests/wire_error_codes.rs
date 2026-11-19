//! Tier-1 contract: the error texts that travel between nodes (storage REST, lock REST) stay byte-identical, and the
//! receiving side maps them back to the same typed error (`toStorageErr`). Nodes of another version compare these
//! strings, so a changed text is a wire break even when every in-process test still passes.
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_errkit::{has, WireCode};

/// (text on the wire, variant). One row per `StorageError` variant: the table is the frozen contract.
const STORAGE_WIRE: &[(&str, StorageError)] = &[
    ("maximum versions exceeded, please delete few versions to proceed", StorageError::MaxVersionsExceeded),
    ("unexpected error, please report this issue at the s3.lite issue tracker", StorageError::Unexpected),
    ("corrupted format", StorageError::CorruptedFormat),
    ("corrupted backend", StorageError::CorruptedBackend),
    ("unformatted drive found", StorageError::UnformattedDisk),
    ("inconsistent drive found", StorageError::InconsistentDisk),
    ("drive does not support O_DIRECT", StorageError::UnsupportedDisk),
    ("drive path full", StorageError::DiskFull),
    ("drive is not directory or mountpoint", StorageError::DiskNotDir),
    ("drive not found", StorageError::DiskNotFound),
    ("drive still did not complete the request", StorageError::DiskOngoingReq),
    ("drive is part of root drive, will not be used", StorageError::DriveIsRoot),
    ("remote drive is faulty", StorageError::FaultyRemoteDisk),
    ("drive is faulty", StorageError::FaultyDisk),
    ("drive access denied", StorageError::DiskAccessDenied),
    ("file not found", StorageError::FileNotFound),
    ("commit metadata is missing", StorageError::CommitMetaMissing),
    ("file version not found", StorageError::FileVersionNotFound),
    ("too many open files, please increase 'ulimit -n'", StorageError::TooManyOpenFiles),
    ("file name too long", StorageError::FileNameTooLong),
    ("volume already exists", StorageError::VolumeExists),
    ("not of regular file type", StorageError::IsNotRegular),
    ("path not found", StorageError::PathNotFound),
    ("volume not found", StorageError::VolumeNotFound),
    ("volume is not empty", StorageError::VolumeNotEmpty),
    ("volume access denied", StorageError::VolumeAccessDenied),
    ("file access denied", StorageError::FileAccessDenied),
    ("file is corrupted", StorageError::FileCorrupt),
    ("bit-rot hash algorithm is invalid", StorageError::BitrotHashAlgoInvalid),
    ("Rename across devices not allowed, please fix your backend configuration", StorageError::CrossDeviceLink),
    ("less data available than what was requested", StorageError::LessData),
    ("more data was sent than what was advertised", StorageError::MoreData),
    ("done for now", StorageError::DoneForNow),
    ("skip this file", StorageError::SkipFile),
    ("ignore this file's contribution toward data-usage", StorageError::IgnoreFileContrib),
    ("XL backend requires fresh drive", StorageError::XLBackend),
    ("drive stale", StorageError::DiskStale),
];

#[test]
fn every_storage_error_has_its_frozen_wire_text() {
    assert_eq!(STORAGE_WIRE.len(), StorageError::ALL.len(), "a variant without a row in the contract table");
    for (text, variant) in STORAGE_WIRE {
        assert_eq!(&variant.to_string(), text, "wire text of {variant:?}");
        assert!(StorageError::ALL.contains(variant), "{variant:?} missing from ALL");
        assert_eq!(StorageError::from_wire(text), Some(*variant));
    }
}

#[test]
fn to_storage_err_restores_the_typed_error_from_its_text() {
    for want in StorageError::ALL.iter().filter(|error| **error != StorageError::DiskStale) {
        let got = to_storage_err(anyhow::anyhow!("{want}"));
        assert!(has(&got, want), "{want:?} was not restored from {:?}", want.to_string());
    }
    let stale = to_storage_err(anyhow::anyhow!("drive stale"));
    assert!(has(&stale, &StorageError::DiskNotFound), "a stale drive is an offline drive for the caller");
}

/// The answers of a peer besides the storage errors, restored by `toStorageErr` as well.
const PEER_WIRE: &[(&str, PeerError)] = &[
    ("Specified Upload ID is not found", PeerError::UploadIDNotFound),
    ("Unsupported rpc API version", PeerError::RPCAPIVersionUnsupported),
    ("Server times are too far apart", PeerError::ServerTimeMismatch),
    ("Server not initialized, please try again", PeerError::ServerNotInitialized),
    ("Not first drive", PeerError::NotFirstDisk),
    ("Waiting on other drives", PeerError::FirstDiskWait),
];

#[test]
fn every_peer_error_has_its_frozen_wire_text_and_is_restored() {
    assert_eq!(PEER_WIRE.len(), PeerError::ALL.len(), "a variant without a row in the contract table");
    for (text, variant) in PEER_WIRE {
        assert_eq!(&variant.to_string(), text, "wire text of {variant:?}");
        let got = to_storage_err(anyhow::anyhow!("{text}"));
        assert!(has(&got, variant), "{variant:?} was not restored from {text:?}");
    }
}

#[test]
fn to_storage_err_keeps_a_text_that_is_not_a_sentinel() {
    let got = to_storage_err(anyhow::anyhow!("some other failure"));
    assert_eq!(got.to_string(), "some other failure");
    assert!(!has(&got, &StorageError::DiskNotFound));
}

/// Lock REST answers: the lock client compares these texts, a peer of another version sends them.
const LOCK_WIRE: &[(&str, LockError)] = &[
    ("lock conflict", LockError::Conflict),
    ("lock not initialized", LockError::NotInitialized),
    ("lock not found", LockError::NotFound),
];

/// Credential failures a peer answers with (`toStorageErr` restores them).
const AUTH_WIRE: &[(&str, AuthTokenError)] = &[
    ("The access key ID you provided does not exist in our records", AuthTokenError::InvalidAccessKeyID),
    ("The access key you provided is disabled", AuthTokenError::AccessKeyDisabled),
    ("Authentication failed, check your access credentials", AuthTokenError::Authentication),
    ("JWT token missing", AuthTokenError::NoAuthToken),
    ("Skewed authentication date/time", AuthTokenError::SkewedAuthTime),
    ("Malformed authentication input", AuthTokenError::MalformedAuth),
];

#[test]
fn lock_rest_texts_are_frozen() {
    assert_eq!(LOCK_WIRE.len(), LockError::ALL.len());
    for (text, variant) in LOCK_WIRE {
        assert_eq!(&variant.to_string(), text);
        assert_eq!(LockError::from_wire(text), Some(*variant));
    }
}

#[test]
fn auth_texts_are_frozen_and_restored() {
    assert_eq!(AUTH_WIRE.len(), AuthTokenError::ALL.len());
    for (text, variant) in AUTH_WIRE {
        assert_eq!(&variant.to_string(), text);
        assert!(has(&to_storage_err(anyhow::anyhow!("{text}")), variant), "{variant:?} not restored");
    }
}
