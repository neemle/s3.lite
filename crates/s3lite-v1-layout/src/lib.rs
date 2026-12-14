//! Drive layout of the current on-disk format (specification nodes 1 and 1C): what the directories and files of a drive
//! are called under either naming set, how an object key and an upload become a path, and the drive format record.

mod keys;
mod layout;
mod naming;
mod places;
mod prefixes;
mod record;
mod uploads;
mod uuid_text;

pub use layout::V1Layout;
pub use naming::{NamingSettings, RootEntry};

#[cfg(test)]
mod tests;
