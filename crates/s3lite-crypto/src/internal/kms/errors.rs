//! PORT OF go-src/internal/kms/errors.go (128 lines)
#![warn(unused_must_use)]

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
const STATUS_FORBIDDEN: i32 = 403;
const STATUS_CONFLICT: i32 = 409;
const STATUS_NOT_FOUND: i32 = 404;
const STATUS_BAD_REQUEST: i32 = 400;
const STATUS_NOT_IMPLEMENTED: i32 = 501;
const STATUS_INTERNAL_SERVER_ERROR: i32 = 500;

// ErrPermission is an error returned by the KMS when it has not
// enough permissions to perform the operation.
pub const ERR_PERMISSION: Error = Error {
    code: STATUS_FORBIDDEN,
    api_code: "kms:NotAuthorized",
    err: "insufficient permissions to perform KMS operation",
    cause: None,
};

// ErrKeyExists is an error returned by the KMS when trying to
// create a key that already exists.
pub const ERR_KEY_EXISTS: Error = Error {
    code: STATUS_CONFLICT,
    api_code: "kms:KeyAlreadyExists",
    err: "key with given key ID already exits",
    cause: None,
};

// ErrKeyNotFound is an error returned by the KMS when trying to
// use a key that does not exist.
pub const ERR_KEY_NOT_FOUND: Error = Error {
    code: STATUS_NOT_FOUND,
    api_code: "kms:KeyNotFound",
    err: "key with given key ID does not exist",
    cause: None,
};

// ErrDecrypt is an error returned by the KMS when the decryption
// of a ciphertext failed.
pub const ERR_DECRYPT: Error = Error {
    code: STATUS_BAD_REQUEST,
    api_code: "kms:InvalidCiphertextException",
    err: "failed to decrypt ciphertext",
    cause: None,
};

// ErrNotSupported is an error returned by the KMS when the requested
// functionality is not supported by the KMS service.
pub const ERR_NOT_SUPPORTED: Error = Error {
    code: STATUS_NOT_IMPLEMENTED,
    api_code: "kms:NotSupported",
    err: "requested functionality is not supported",
    cause: None,
};

// Error is a KMS error that can be translated into an S3 API error.
//
// It does not implement the standard error Unwrap interface for
// better error log messages.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub code: i32,            // The HTTP status code returned to the client
    pub api_code: &'static str, // The API error code identifying the error
    pub err: &'static str,     // The error message returned to the client
    pub cause: Option<String>, // Optional, lower level error cause.
}

impl Error {
    pub fn error(&self) -> String {
        self.cause
            .as_ref()
            .map_or_else(|| self.err.to_string(), |cause| format!("{}: {}", self.err, cause))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for Error {}

pub fn err_key_creation_failed(err: impl std::fmt::Display) -> Error {
    Error {
        code: STATUS_INTERNAL_SERVER_ERROR,
        api_code: "kms:KeyCreationFailed",
        err: "failed to create KMS key",
        cause: Some(err.to_string()),
    }
}

pub(crate) fn err_listing_keys_failed(err: impl std::fmt::Display) -> Error {
    Error {
        code: STATUS_INTERNAL_SERVER_ERROR,
        api_code: "kms:KeyListingFailed",
        err: "failed to list keys at the KMS",
        cause: Some(err.to_string()),
    }
}

pub(crate) fn err_key_generation_failed(err: impl std::fmt::Display) -> Error {
    Error {
        code: STATUS_INTERNAL_SERVER_ERROR,
        api_code: "kms:KeyGenerationFailed",
        err: "failed to generate data key with KMS key",
        cause: Some(err.to_string()),
    }
}

pub(crate) fn err_decryption_failed(err: impl std::fmt::Display) -> Error {
    Error {
        code: STATUS_INTERNAL_SERVER_ERROR,
        api_code: "kms:DecryptionFailed",
        err: "failed to decrypt ciphertext with KMS key",
        cause: Some(err.to_string()),
    }
}

// Helper (no Go counterpart): stand-in for errors.Is(err, target) on sentinel errors
// of third-party SDKs; compares the error chain by message.
pub fn error_matches(err: &anyhow::Error, target: &dyn std::fmt::Display) -> bool {
    let target_text = target.to_string();
    err.chain().any(|cause| cause.to_string() == target_text)
}
