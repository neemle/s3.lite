//! The reads that work on the indexed metadata of an xl.meta without decoding every version, and the helpers that choose
//! between them and the full load: `get_file_info`, the version listings and the read of the metadata part of a file.

mod constants;
mod read_versions;
mod metadata_file;

use constants::{SECOND};
use read_versions::{metadata_only, read_metadata};
