//! The object API helpers that need no node: bucket and object name rules, multipart ETags, the compression filters, part
//! number ranges and the free space check of the drives.

mod an_object;
mod reader_stream;

use an_object::{cleanup_log, compression, headers};
