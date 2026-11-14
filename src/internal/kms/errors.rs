//! PORT OF go-src/internal/kms/errors.go (128 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Go's http.StatusXXX codes used below.
const StatusForbidden: i32 = 403;
const StatusConflict: i32 = 409;
const StatusNotFound: i32 = 404;
const StatusBadRequest: i32 = 400;
const StatusNotImplemented: i32 = 501;
const StatusInternalServerError: i32 = 500;

// ErrPermission is an error returned by the KMS when it has not
// enough permissions to perform the operation.
pub const ErrPermission: Error = Error {
    Code: StatusForbidden,
    APICode: "kms:NotAuthorized",
    Err: "insufficient permissions to perform KMS operation",
    Cause: None,
};

// ErrKeyExists is an error returned by the KMS when trying to
// create a key that already exists.
pub const ErrKeyExists: Error = Error {
    Code: StatusConflict,
    APICode: "kms:KeyAlreadyExists",
    Err: "key with given key ID already exits",
    Cause: None,
};

// ErrKeyNotFound is an error returned by the KMS when trying to
// use a key that does not exist.
pub const ErrKeyNotFound: Error = Error {
    Code: StatusNotFound,
    APICode: "kms:KeyNotFound",
    Err: "key with given key ID does not exist",
    Cause: None,
};

// ErrDecrypt is an error returned by the KMS when the decryption
// of a ciphertext failed.
pub const ErrDecrypt: Error = Error {
    Code: StatusBadRequest,
    APICode: "kms:InvalidCiphertextException",
    Err: "failed to decrypt ciphertext",
    Cause: None,
};

// ErrNotSupported is an error returned by the KMS when the requested
// functionality is not supported by the KMS service.
pub const ErrNotSupported: Error = Error {
    Code: StatusNotImplemented,
    APICode: "kms:NotSupported",
    Err: "requested functionality is not supported",
    Cause: None,
};

// Error is a KMS error that can be translated into an S3 API error.
//
// It does not implement the standard error Unwrap interface for
// better error log messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub Code: i32,            // The HTTP status code returned to the client
    pub APICode: &'static str, // The API error code identifying the error
    pub Err: &'static str,     // The error message returned to the client
    pub Cause: Option<String>, // Optional, lower level error cause.
}

impl Error {
    pub fn Error(&self) -> String {
        match &self.Cause {
            None => self.Err.to_string(),
            Some(cause) => format!("{}: {}", self.Err, cause),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for Error {}

pub fn errKeyCreationFailed(err: impl std::fmt::Display) -> Error {
    Error {
        Code: StatusInternalServerError,
        APICode: "kms:KeyCreationFailed",
        Err: "failed to create KMS key",
        Cause: Some(err.to_string()),
    }
}

pub fn errKeyDeletionFailed(err: impl std::fmt::Display) -> Error {
    Error {
        Code: StatusInternalServerError,
        APICode: "kms:KeyDeletionFailed",
        Err: "failed to delete KMS key",
        Cause: Some(err.to_string()),
    }
}

pub fn errListingKeysFailed(err: impl std::fmt::Display) -> Error {
    Error {
        Code: StatusInternalServerError,
        APICode: "kms:KeyListingFailed",
        Err: "failed to list keys at the KMS",
        Cause: Some(err.to_string()),
    }
}

pub fn errKeyGenerationFailed(err: impl std::fmt::Display) -> Error {
    Error {
        Code: StatusInternalServerError,
        APICode: "kms:KeyGenerationFailed",
        Err: "failed to generate data key with KMS key",
        Cause: Some(err.to_string()),
    }
}

pub fn errDecryptionFailed(err: impl std::fmt::Display) -> Error {
    Error {
        Code: StatusInternalServerError,
        APICode: "kms:DecryptionFailed",
        Err: "failed to decrypt ciphertext with KMS key",
        Cause: Some(err.to_string()),
    }
}

// Helper (no Go counterpart): stand-in for errors.Is(err, target) on sentinel errors
// of third-party SDKs; compares the error chain by message.
pub fn errors_Is(err: &anyhow::Error, target: &dyn std::fmt::Display) -> bool {
    let t = target.to_string();
    err.chain().any(|e| e.to_string() == t)
}
