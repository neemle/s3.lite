//! A local drive of the current on-disk format (specification nodes 4A, 1C and 4C section 1): volumes, files, the trash,
//! version records, upload commit, part checks and the walk of one drive. What files are called, how records are coded
//! and how shards are sized come from the format ports given to the drive.
//!
//! Calls block. Deadlines, the expected drive identity and health belong to a guard around the drive.

#[cfg(test)]
mod tests;
