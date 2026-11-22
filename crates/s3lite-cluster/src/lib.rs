//! s3lite-cluster: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod admin_server_info;
pub use admin_server_info::*;
pub mod bootstrap_messages;
pub use bootstrap_messages::*;
pub mod notification;
pub use notification::*;
pub mod peer_rest_client;
pub use peer_rest_client::*;
pub mod service;
pub use service::*;
