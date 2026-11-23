use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Error is the generic type for any error happening during tag
/// parsing.
// NOTE: shadows prelude's `Error` alias inside this module; anyhow::Error is spelled out below.
#[derive(Debug)]
pub struct Error {
    pub err: Option<anyhow::Error>,
}

// Typed errors travel through `&Error` -> `Error` copies (toAPIErrorCode): copy by message.
impl Clone for Error {
    fn clone(&self) -> Self {
        Error { err: self.err.as_ref().map(|error| anyhow::anyhow!("{}", error)) }
    }
}

impl Error {
/// Error 'error' compatible method.
    pub fn error(&self) -> String {
        self.err.as_ref().map_or_else(
            || "lifecycle: cause <nil>".to_string(),
            std::string::ToString::to_string,
        )
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.err.as_ref().map(|error| error.as_ref() as &(dyn std::error::Error + 'static))
    }
}
