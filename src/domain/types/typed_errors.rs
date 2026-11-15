//! PORT OF go-src/cmd/typed-errors.go (133 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;

// IamError - failures of the IAM sub-system (users, groups, policies, service accounts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum IamError {
    /// error returned in IAM subsystem when user doesn't exist.
    #[error("Specified user does not exist")]
    NoSuchUser,
    /// error returned by IAM when a use a builtin IDP command when they could mean
    /// to use a LDAP command.
    #[error("Specified user does not exist. If you meant a user in LDAP please use command under `mc idp ldap`")]
    NoSuchUserLDAPWarn,
    /// error returned when service account is not found
    #[error("Specified service account does not exist")]
    NoSuchServiceAccount,
    /// error returned when temporary account is not found
    #[error("Specified temporary account does not exist")]
    NoSuchTempAccount,
    /// error returned in IAM subsystem when an account doesn't exist.
    #[error("Specified account does not exist")]
    NoSuchAccount,
    /// error returned when access key is not found
    #[error("Specified access key does not exist")]
    NoSuchAccessKey,
    /// error returned in IAM subsystem when groups doesn't exist.
    #[error("Specified group does not exist")]
    NoSuchGroup,
    /// error returned in IAM subsystem when a policy attach/detach request has no
    /// net effect, i.e. it is already applied.
    #[error("Specified policy update has no net effect")]
    NoPolicyToAttachOrDetach,
    /// error returned in IAM subsystem when a non-empty group needs to be
    /// deleted.
    #[error("Specified group is not empty - cannot remove it")]
    GroupNotEmpty,
    /// error returned in IAM subsystem when a group is disabled
    #[error("Specified group is disabled")]
    GroupDisabled,
    /// error returned in IAM subsystem when policy doesn't exist.
    #[error("Specified canned policy does not exist")]
    NoSuchPolicy,
    /// error returned when policy to be deleted is in use.
    #[error("Specified policy is in use and cannot be deleted.")]
    PolicyInUse,
    /// error returned when more than a single policy is specified when only one is
    /// expected.
    #[error("Only a single policy may be specified here.")]
    TooManyPolicies,
    /// error returned in IAM subsystem when an external users systems is configured.
    #[error("Specified IAM action is not allowed")]
    IAMActionNotAllowed,
    /// error returned in IAM service account
    #[error("Specified service account action is not allowed")]
    IAMServiceAccountNotAllowed,
    /// error returned in IAM subsystem when IAM sub-system is still being initialized.
    #[error("IAM sub-system is being initialized, please try again")]
    IAMNotInitialized,
    /// error returned for session policies > 2048
    #[error("Session policy should not exceed 2048 characters")]
    SessionPolicyTooLarge,
    /// error returned when group name contains reserved characters
    #[error("Group name contains reserved characters '=' or ','")]
    GroupNameContainsReservedChars,
}

// RequestError - a client request that cannot be served as sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RequestError {
    /// RequestError::InvalidArgument means that input argument is invalid.
    #[error("Invalid arguments specified")]
    InvalidArgument,
    /// RequestError::MethodNotAllowed means that method is not allowed.
    #[error("Method not allowed")]
    MethodNotAllowed,
    /// RequestError::SignatureMismatch means signature did not match.
    #[error("Signature does not match")]
    SignatureMismatch,
    /// When upload object size is greater than 5G in a single PUT/POST operation.
    #[error("Object size larger than allowed limit")]
    DataTooLarge,
    /// When upload object size is less than what was expected.
    #[error("Object size smaller than expected")]
    DataTooSmall,
    /// returned when given range value is not valid.
    #[error("Invalid range")]
    InvalidRange,
    /// returned when given range value exceeds
    /// the source object size.
    #[error("Range specified exceeds source object size")]
    InvalidRangeSource,
    /// error returned for a negative actual size.
    #[error("Invalid Decompressed Size")]
    InvalidDecompressedSize,
    /// error returned when PartNumber is greater than the maximum allowed 10000 parts
    #[error("Part number is greater than the maximum allowed 10000 parts")]
    InvalidMaxParts,
}

// PeerError - answers of a cluster peer besides the storage errors; the Display text is the wire text
// (restored from a peer's answer by `toStorageErr`, pinned by tests/wire_error_codes.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PeerError {
    /// error returned when upload id not found
    #[error("Specified Upload ID is not found")]
    UploadIDNotFound,
    /// unsupported rpc API version.
    #[error("Unsupported rpc API version")]
    RPCAPIVersionUnsupported,
    /// server times are too far apart.
    #[error("Server times are too far apart")]
    ServerTimeMismatch,
    /// server not initialized.
    #[error("Server not initialized, please try again")]
    ServerNotInitialized,
    /// error returned by disks which are to be initialized are waiting for the
    /// first server to initialize them in distributed set to initialize them.
    #[error("Not first drive")]
    NotFirstDisk,
    /// error returned by first disk waiting to initialize other servers.
    #[error("Waiting on other drives")]
    FirstDiskWait,
}

impl s3lite_errkit::WireCode for PeerError {
    const ALL: &'static [PeerError] = &[
        PeerError::UploadIDNotFound,
        PeerError::RPCAPIVersionUnsupported,
        PeerError::ServerTimeMismatch,
        PeerError::ServerNotInitialized,
        PeerError::NotFirstDisk,
        PeerError::FirstDiskWait,
    ];
}

// SftpAuthError - credentials the SFTP gateway refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SftpAuthError {
    /// error returned in SFTP when user used public key without certificate
    #[error("public key authentication without certificate is not accepted")]
    SftpPublicKeyWithoutCert,
    /// error returned in SFTP when user used certificate which does not contain principal(s)
    #[error("certificates without principal(s) are not accepted")]
    SftpCertWithoutPrincipals,
}

s3lite_gostd::typed_error_copy!(IamError, RequestError, PeerError, SftpAuthError);
