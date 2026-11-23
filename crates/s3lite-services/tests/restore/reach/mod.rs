//! Restores that meet an unreachable peer, a pool change, a slow lock, a node that stops and entries that others rewrote.

mod restore_that;
mod an_lock;

use restore_that::{drive_paths, node_with_object};
