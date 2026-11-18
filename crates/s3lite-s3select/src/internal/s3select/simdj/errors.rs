//! PORT OF go-src/internal/s3select/simdj/errors.go (56 lines)
#![warn(unused_must_use)]

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

#[derive(Debug)]
pub struct s3Error {
    pub code: String,
    pub message: String,
    pub statusCode: i32,
}

impl s3Error {

    pub fn ErrorCode(&self) -> String {
        self.code.clone()
    }

    pub fn ErrorMessage(&self) -> String {
        self.message.clone()
    }

    pub fn HTTPStatusCode(&self) -> i32 {
        self.statusCode
    }

}

impl std::fmt::Display for s3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for s3Error {}
