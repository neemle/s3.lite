//! s3lite-request-auth: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).

pub mod auth_handler_unread_tags;
pub use auth_handler_unread_tags::*;
