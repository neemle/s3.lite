//! Go package `internal/event`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod target;
mod arn;
pub use arn::*;
mod config;
pub use config::*;
mod errors;
pub use errors::*;
mod event;
pub use event::*;
mod name;
pub use name::*;
mod rules;
pub use rules::*;
mod rulesmap;
pub use rulesmap::*;
mod targetid;
pub use targetid::*;
mod targetidset;
pub use targetidset::*;
mod targetlist;
pub use targetlist::*;
