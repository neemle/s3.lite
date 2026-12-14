//! Drive layout of the current on-disk format (specification nodes 1 and 1C): what the directories and files of a drive
//! are called under either naming set, how an object key and an upload become a path, and the drive format record.

mod layout;
mod naming;

pub use layout::V1Layout;
pub use naming::NamingSettings;

#[cfg(test)]
mod tests;
