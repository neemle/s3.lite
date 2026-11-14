//! PORT OF go-src/cmd/typed-errors.go (133 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;

// errInvalidArgument means that input argument is invalid.
pub static errInvalidArgument: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Invalid arguments specified");

// errMethodNotAllowed means that method is not allowed.
pub static errMethodNotAllowed: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Method not allowed");

// errSignatureMismatch means signature did not match.
pub static errSignatureMismatch: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Signature does not match");

// When upload object size is greater than 5G in a single PUT/POST operation.
pub static errDataTooLarge: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Object size larger than allowed limit");

// When upload object size is less than what was expected.
pub static errDataTooSmall: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Object size smaller than expected");

// errServerNotInitialized - server not initialized.
pub static errServerNotInitialized: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Server not initialized, please try again");

// errRPCAPIVersionUnsupported - unsupported rpc API version.
pub static errRPCAPIVersionUnsupported: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Unsupported rpc API version");

// errServerTimeMismatch - server times are too far apart.
pub static errServerTimeMismatch: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Server times are too far apart");

// errInvalidRange - returned when given range value is not valid.
pub static errInvalidRange: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Invalid range");

// errInvalidRangeSource - returned when given range value exceeds
// the source object size.
pub static errInvalidRangeSource: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Range specified exceeds source object size");

// error returned by disks which are to be initialized are waiting for the
// first server to initialize them in distributed set to initialize them.
pub static errNotFirstDisk: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Not first drive");

// error returned by first disk waiting to initialize other servers.
pub static errFirstDiskWait: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Waiting on other drives");

// error returned for a negative actual size.
pub static errInvalidDecompressedSize: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Invalid Decompressed Size");

// error returned in IAM subsystem when user doesn't exist.
pub static errNoSuchUser: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified user does not exist");

// error returned by IAM when a use a builtin IDP command when they could mean
// to use a LDAP command.
pub static errNoSuchUserLDAPWarn: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new(
    "Specified user does not exist. If you meant a user in LDAP please use command under `mc idp ldap`",
);

// error returned when service account is not found
pub static errNoSuchServiceAccount: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified service account does not exist");

// error returned when temporary account is not found
pub static errNoSuchTempAccount: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified temporary account does not exist");

// error returned when access key is not found
pub static errNoSuchAccessKey: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified access key does not exist");

// error returned in IAM subsystem when an account doesn't exist.
pub static errNoSuchAccount: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified account does not exist");

// error returned in IAM subsystem when groups doesn't exist.
pub static errNoSuchGroup: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified group does not exist");

// error returned in IAM subsystem when a policy attach/detach request has no
// net effect, i.e. it is already applied.
pub static errNoPolicyToAttachOrDetach: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified policy update has no net effect");

// error returned in IAM subsystem when a non-empty group needs to be
// deleted.
pub static errGroupNotEmpty: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified group is not empty - cannot remove it");

// error returned in IAM subsystem when a group is disabled
pub static errGroupDisabled: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified group is disabled");

// error returned in IAM subsystem when policy doesn't exist.
pub static errNoSuchPolicy: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified canned policy does not exist");

// error returned when policy to be deleted is in use.
pub static errPolicyInUse: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified policy is in use and cannot be deleted.");

// error returned when more than a single policy is specified when only one is
// expected.
pub static errTooManyPolicies: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Only a single policy may be specified here.");

// error returned in IAM subsystem when an external users systems is configured.
pub static errIAMActionNotAllowed: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified IAM action is not allowed");

// error returned in IAM service account
pub static errIAMServiceAccountNotAllowed: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified service account action is not allowed");

// error returned in IAM subsystem when IAM sub-system is still being initialized.
pub static errIAMNotInitialized: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("IAM sub-system is being initialized, please try again");

// error returned when upload id not found
pub static errUploadIDNotFound: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Specified Upload ID is not found");

// error returned when PartNumber is greater than the maximum allowed 10000 parts
pub static errInvalidMaxParts: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Part number is greater than the maximum allowed 10000 parts");

// error returned for session policies > 2048
pub static errSessionPolicyTooLarge: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Session policy should not exceed 2048 characters");

// error returned in SFTP when user used public key without certificate
pub static errSftpPublicKeyWithoutCert: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("public key authentication without certificate is not accepted");

// error returned in SFTP when user used certificate which does not contain principal(s)
pub static errSftpCertWithoutPrincipals: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("certificates without principal(s) are not accepted");

// error returned when group name contains reserved characters
pub static errGroupNameContainsReservedChars: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("Group name contains reserved characters '=' or ','");
