//! PORT OF go-src/cmd/is-dir-empty_other.go (30 lines)
//! Non-unix fallback.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

pub fn isDirEmpty(host: &dyn XlStorageHost, dirname: &str, legacy: bool) -> bool {
    match std::fs::read_dir(dirname) {
        Ok(mut it) => it.next().is_none(),
        Err(_) => false,
    }
}
