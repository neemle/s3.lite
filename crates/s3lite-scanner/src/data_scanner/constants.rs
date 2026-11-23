use std::time::Duration;

// Go stdlib errors: Is / Join








 // Go os: FileMode, ModeDir
 // Go path: Dir, Base

pub(crate) const DATA_SCANNER_SLEEP_PER_FOLDER: Duration = Duration::from_millis(1);

// Time to wait between folders.
pub(crate) const DATA_USAGE_UPDATE_DIR_CYCLES: usize = 16;

// Visit all folders every n cycles.
pub(crate) const DATA_SCANNER_COMPACT_LEAST_OBJECT: usize = 500;

// Compact when there is less than this many objects in a branch.
pub(crate) const DATA_SCANNER_COMPACT_AT_CHILDREN: usize = 10000;

// Compact when there are this many children in a branch.
pub(crate) const DATA_SCANNER_COMPACT_AT_FOLDERS: usize = DATA_SCANNER_COMPACT_AT_CHILDREN / 4;
