//! vendor shim `azcore` (owner: G4) -- stand-in for github.com/Azure/azure-sdk-for-go/sdk/azcore
//! (+ azcore/to).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashMap;

/// ResponseError is returned when a request is made to a service and
/// the service returns a non-success HTTP status code.
#[derive(Debug, Clone, Default)]
pub struct ResponseError {
    /// ErrorCode is the error code returned by the resource provider if available.
    pub ErrorCode: String,
    /// StatusCode is the HTTP status code as defined in https://pkg.go.dev/net/http#pkg-constants.
    pub StatusCode: i32,
    /// RawResponse is the underlying HTTP response (status line, headers, body), flattened.
    pub RawResponse: Option<RawResponse>,
}

/// Flattened http.Response carried by ResponseError.
#[derive(Debug, Clone, Default)]
pub struct RawResponse {
    pub Status: String,
    pub StatusCode: i32,
    pub Header: HashMap<String, Vec<String>>,
    pub Body: Vec<u8>,
    pub Method: String,
    pub URL: String,
}

impl std::fmt::Display for ResponseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::new();
        match &self.RawResponse {
            None => {
                return write!(f, "{}", self.ErrorCode);
            }
            Some(raw) => {
                s.push_str(&format!("{} {}\n", raw.Method, raw.URL));
                s.push_str(&"-".repeat(80));
                s.push('\n');
                s.push_str(&format!("RESPONSE {}: {}\n", raw.StatusCode, raw.Status));
                if self.ErrorCode != "" {
                    s.push_str(&format!("ERROR CODE: {}\n", self.ErrorCode));
                } else {
                    s.push_str("ERROR CODE UNAVAILABLE\n");
                }
                s.push_str(&"-".repeat(80));
                s.push('\n');
                if raw.Body.len() > 0 {
                    s.push_str(&String::from_utf8_lossy(&raw.Body));
                    s.push('\n');
                } else {
                    s.push_str("Response contained no body\n");
                }
                s.push_str(&"-".repeat(80));
                s.push('\n');
            }
        }
        write!(f, "{}", s)
    }
}

impl std::error::Error for ResponseError {}

/// azcore/to helpers.
pub mod to {
    /// Ptr returns a pointer to the provided value. Rust: pointers are `Option<T>`,
    /// callers wrap the result in `Some(..)` themselves.
    pub fn Ptr<T>(v: T) -> T {
        v
    }

    /// SliceOfPtrs returns a slice of *T from the specified values.
    pub fn SliceOfPtrs<T>(vv: Vec<T>) -> Vec<Option<T>> {
        vv.into_iter().map(Some).collect()
    }
}
