//! One version of an xl.meta: the object, the delete marker and the legacy object, their validity, signature, header
//! and conversion into the `FileInfo` the object layer works with.

mod constants;
mod object_version;
mod object_version_2;

use constants::{SECOND};
use object_version::{legacy_object, legacy_version, marker_version, object_version, rich_object_version, stored_marker, stored_object, sys};
