//! PORT OF go-src/internal/mountinfo/mountinfo.go (38 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;


// mountInfo - This represents a single line in /proc/mounts.
#[derive(Debug, Clone, Default)]
pub struct mountInfo {
    pub Device: String,
    pub Path: String,
    pub FSType: String,
    pub Options: Vec<String>,
    pub Freq: String,
    pub Pass: String,
}

impl mountInfo {
    pub fn String(&self) -> String {
        self.Path.clone()
    }
}

impl std::fmt::Display for mountInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Path)
    }
}

// mountInfos - This represents the entire /proc/mounts.
#[derive(Debug, Clone, Default)]
pub struct mountInfos(pub Vec<mountInfo>);
