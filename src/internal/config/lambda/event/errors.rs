//! PORT OF go-src/internal/config/lambda/event/errors.go (49 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// ErrUnknownRegion - unknown region error.
#[derive(Clone, Debug, Default)]
pub struct ErrUnknownRegion {
    pub Region: String,
}

impl ErrUnknownRegion {
    pub fn Error(&self) -> String {
        format!("unknown region '{}'", self.Region)
    }
}
impl std::fmt::Display for ErrUnknownRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrUnknownRegion {}

// ErrARNNotFound - ARN not found error.
#[derive(Clone, Debug, Default)]
pub struct ErrARNNotFound {
    pub ARN: ARN,
}

impl ErrARNNotFound {
    pub fn Error(&self) -> String {
        format!("ARN '{}' not found", self.ARN)
    }
}
impl std::fmt::Display for ErrARNNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrARNNotFound {}

// ErrInvalidARN - invalid ARN error.
#[derive(Clone, Debug, Default)]
pub struct ErrInvalidARN {
    pub ARN: String,
}

impl ErrInvalidARN {
    pub fn Error(&self) -> String {
        format!("invalid ARN '{}'", self.ARN)
    }
}
impl std::fmt::Display for ErrInvalidARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ErrInvalidARN {}
