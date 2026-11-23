//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan).
#![warn(unused_must_use)]


pub mod lock_rest_client;
pub mod peer_rest_client;
pub mod peer_s3_client;
pub mod storage_rest_client;

pub use lock_rest_client::*;
pub use peer_rest_client::*;
pub use peer_s3_client::*;
pub use storage_rest_client::*;
