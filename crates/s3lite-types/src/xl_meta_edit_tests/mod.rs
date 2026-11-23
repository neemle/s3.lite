//! Changing a loaded xl.meta: deleting a version in all the ways the object layer asks for, updating an object version,
//! the free versions that track tiered content, and the data directories that versions share.

mod constants;
mod marker_version;
mod version_inline;
mod version_are;

