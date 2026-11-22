//! s3lite-request-auth: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod auth_handler;
pub use auth_handler::*;
pub mod auth_handler_unread_tags;
pub use auth_handler_unread_tags::*;
pub mod jwt;
pub use jwt::*;
pub mod sigv4_verify;
pub use sigv4_verify::*;
