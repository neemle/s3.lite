//! PORT OF go-src/internal/s3select/simdj/errors.go (56 lines)
#![warn(unused_must_use)]

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

#[derive(Debug)]
pub struct S3Error {
    pub code: String,
    pub message: String,
    pub status_code: i32,
}

impl S3Error {

    pub fn error_code(&self) -> String {
        self.code.clone()
    }

    pub fn error_message(&self) -> String {
        self.message.clone()
    }

    pub fn http_status_code(&self) -> i32 {
        self.status_code
    }

}

impl std::fmt::Display for S3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for S3Error {}
