//! Sorted listing entries: ordering, forwarding, filtering, the two-way merge, entry classification and the quorum
//! resolution of one name across several drives.

mod name_directory;
mod entry_resolving;
mod resolving_buffers;

use name_directory::{es};
