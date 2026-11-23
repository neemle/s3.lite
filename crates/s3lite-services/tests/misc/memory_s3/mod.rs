//! A small in-memory S3 behind a loopback HTTP/1.1 listener, for tests of code that talks to a remote S3 endpoint (batch
//! replication, tiering). Buckets (with or without versioning), versions and delete markers, tags, metadata, multipart
//! objects (read by part number), ranges, conditional reads, ListObjectsV2 and the versions listing, multipart uploads,
//! and a recording of every request. Signatures are not checked. A rule makes a matching request fail.

mod request;
mod stored_version;
mod object_spec;
mod fail_rule;
mod bucket;
mod upload;
mod state;
mod memory_s3;
mod version_upload;
mod version_object;
mod percent_date;
mod reply;

pub use object_spec::ObjectSpec;
pub use fail_rule::FailRule;
pub use memory_s3::MemoryS3;

