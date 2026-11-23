//! Panic paths and hostile input: no call panics on odd volume or path names, bad sizes or offsets, nothing is ever
//! created
//! outside the drive, a panicking engine hook unwinds to the caller without damaging the drive.

mod probe_never;
mod panicking_hook;
mod constants;

use probe_never::{guarded};
use constants::{HOSTILE_BASE_NAMES};
