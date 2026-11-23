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
mod read_upload;
mod version_object;
mod decode_percent;
mod reply;

pub use request::Request;
pub use stored_version::StoredVersion;
pub use object_spec::ObjectSpec;
pub use fail_rule::FailRule;
pub use memory_s3::MemoryS3;

use bucket::{Bucket};
use upload::{Upload};
use state::{State};
use read_upload::{accept_loop, store_version};
use version_object::{delete_object, get_object, get_tagging, list_objects, list_versions, payload};
use decode_percent::{decode_chunked, fingerprint, http_date, iso_date, parse_range, percent_decode, percent_encode, xml_values};
use reply::{Reply};
