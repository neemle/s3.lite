//! Opening a drive under the conditions a server meets: a path that is no drive, a root disk, a failing format
//! file, single-drive mode, O_DIRECT and sync modes, a drive that disappears or is replaced, and the cleanup of the
//! trash.

mod knobs;
mod drive_disk;
mod an_server;

use knobs::{Knobs};
use drive_disk::{fresh_dir, open_with, purgeable_entries};
