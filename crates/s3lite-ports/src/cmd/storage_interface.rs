//! PORT OF go-src/cmd/storage-interface.go (113 lines)
#![warn(unused_must_use)]



pub use crate::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};

// Go: StorageAPI embeds fmt.Stringer, so interface values format with %s/%v.
impl std::fmt::Display for dyn StorageAPI {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
