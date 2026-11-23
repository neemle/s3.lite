//! The older encodings of an xl.meta that are still read: the version headers of format versions 1 and 2, the version
//! entries of metadata version 1, the xl.json of the first format, and the repairs a load applies to files that older
//! releases wrote.

mod constants;
mod header_version;
mod are_that;

use constants::{SECOND, WINDOW};
use header_version::{compressed_object, indexes_after_load, marker_with, sys_text};
