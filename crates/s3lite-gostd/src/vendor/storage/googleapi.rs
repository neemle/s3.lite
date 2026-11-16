//! vendor shim `googleapi` (owner: G4) -- stand-in for google.golang.org/api/googleapi.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashMap;

/// ErrorItem is a detailed error code & message from the Google API frontend.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ErrorItem {
    /// Reason is the typed error code. For example: "some_example".
    pub Reason: String,
    /// Message is the human-readable description of the error.
    pub Message: String,
}

/// Error contains an error response from the Google API server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Error {
    /// Code is the HTTP response status code and will always be populated.
    pub Code: i32,
    /// Message is the server response message and is only populated when
    /// explicitly referenced by the JSON server response.
    pub Message: String,
    /// Details provide more context to an error.
    pub Details: Vec<serde_json::Value>,
    /// Body is the raw response returned by the server.
    pub Body: String,
    pub Header: HashMap<String, Vec<String>>,
    /// Errors contains a list of errors.
    pub Errors: Vec<ErrorItem>,
    /// err is typically a *url.Error.
    pub err: Option<String>,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.Message != "" {
            write!(f, "googleapi: Error {}: {}", self.Code, self.Message)?;
        } else {
            write!(f, "googleapi: got HTTP response code {} with body: {}", self.Code, self.Body)?;
        }
        if self.Details.len() > 0 {
            write!(f, "\nDetails:")?;
            for d in self.Details.iter() {
                write!(f, "\n{}", d)?;
            }
        }
        for item in self.Errors.iter() {
            write!(f, "\nMore details:\nReason: {}, Message: {}", item.Reason, item.Message)?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Unwrap returns the wrapped error, if any.
    pub fn Unwrap(&self) -> Option<&str> {
        self.err.as_deref()
    }
}

/// CheckResponse returns an error (of type googleapi::Error) if the response status code is not 2xx.
pub fn CheckResponse(statusCode: i32, body: &str) -> std::result::Result<(), anyhow::Error> {
    if statusCode >= 200 && statusCode <= 299 {
        return Ok(());
    }
    let mut e = Error { Code: statusCode, Body: body.to_string(), ..Default::default() };
    // Try to parse {"error": {"code":..,"message":..,"errors":[{"reason","message"}]}}
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(er) = v.get("error") {
            if let Some(c) = er.get("code").and_then(|c| c.as_i64()) {
                e.Code = c as i32;
            }
            if let Some(m) = er.get("message").and_then(|m| m.as_str()) {
                e.Message = m.to_string();
            }
            if let Some(items) = er.get("errors").and_then(|i| i.as_array()) {
                for it in items {
                    e.Errors.push(ErrorItem {
                        Reason: it.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        Message: it.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    });
                }
            }
            if let Some(d) = er.get("details").and_then(|d| d.as_array()) {
                e.Details = d.clone();
            }
        }
    }
    Err(anyhow::Error::new(e))
}
