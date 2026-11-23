//! A remote S3 endpoint for the replication tests: one versioned bucket in memory behind the scripted HTTP server, with
//! objects and versions, delete markers, multipart uploads, tagging, the health endpoint, and failures injected per call.

mod remote_version;
mod injected;
mod upload;
mod remote_state;
mod remote_s3;
mod call_object;
mod tagging_upload;

pub use remote_version::RemoteVersion;
pub use remote_state::RemoteState;
pub use remote_s3::RemoteS3;

use injected::{Injected};
use upload::{Upload};
use call_object::{decoded_body, error, find_version, handle, next_version_id, stored_headers};
use tagging_upload::{complete_upload, get_tagging, put_part, start_upload};
