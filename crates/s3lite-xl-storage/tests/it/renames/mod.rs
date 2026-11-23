//! RenameData and the delete / update paths that go with it, on current and on legacy (xl.json) drives, including the
//! failures that must leave nothing behind.

mod object_data;
mod deleting_missing;

use object_data::{cancelled, object_dir};
