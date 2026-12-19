//! A local drive of the current on-disk format (specification nodes 4A, 1C and 4C section 1): volumes, files, the trash,
//! version records, upload commit, part checks and the walk of one drive. What files are called, how records are coded
//! and how shards are sized come from the format ports given to the drive.
//!
//! Calls block. Deadlines, the expected drive identity and health belong to a guard around the drive.

mod commit;
mod convert;
mod counters;
mod delete;
mod drive;
mod errors;
mod files;
mod identity;
mod local;
mod merge;
mod parts;
mod paths;
mod plain;
mod port;
mod records;
mod rename;
mod stat;
mod tier;
mod trash;
mod undo;
mod unreferenced;
mod versions;
mod volumes;
mod walk;
mod write;

pub use drive::{DriveSettings, Formats, V1Drive};

#[cfg(test)]
mod tests;
