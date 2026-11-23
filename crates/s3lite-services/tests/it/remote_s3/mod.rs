//! A remote S3 endpoint for the replication tests: one versioned bucket in memory behind the scripted HTTP server, with
//! objects and versions, delete markers, multipart uploads, tagging, the health endpoint, and failures injected per call.

mod remote_version;
mod injected;
mod upload;
mod remote_state;
mod remote_s3;
mod call_object;
mod tagging_upload;

pub use remote_s3::RemoteS3;
#[allow(unused_imports)]
pub use remote_version::RemoteVersion;

