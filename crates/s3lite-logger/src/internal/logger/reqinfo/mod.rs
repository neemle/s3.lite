//! PORT OF go-src/internal/logger/reqinfo.go (172 lines)

#![warn(unused_must_use)]

mod key_val;
mod object_version;
mod req_field;
mod req_info;
mod req_info_locks_tags;
mod request_origin;
mod req_info_ptr;

pub use key_val::KeyVal;
pub use object_version::ObjectVersion;
pub use req_field::ReqField;
pub use req_info::{get_req_info, new_req_info, request_info, set_req_info};
pub use req_info_locks_tags::ReqInfo;
pub use request_origin::RequestOrigin;
pub use req_info_ptr::ReqInfoPtr;
pub use s3lite_ctx::Ctx;

#[cfg(test)]
#[path = "req_info_tests.rs"]
mod tests;
