//! The set topology of a pool: how a drive that was lost is connected again and put back at its place (or refused), what
//! is reported about the drives that cannot be connected, the list of deleted buckets of the drives, and the operations
//! of the sets over objects (copy between sets, uploads, bulk and prefix deletes).

mod constants;
mod format_drive;
mod copy_an;

use constants::{BUCKET, V1, V2};
use format_drive::{names_in_set, sets_of};
