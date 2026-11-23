//! PORT OF go-src/cmd/object-api-options.go (560 lines)

#![warn(unused_must_use)]

mod opts_put;
mod replication_source;

pub use opts_put::{complete_multipart_opts, copy_dst_opts, copy_src_opts, del_opts, parse_rfc3339, put_opts_from_req};
pub(crate) use opts_put::{parse_source_time, put_opts_from_headers};

use replication_source::{ReplicationSource};
