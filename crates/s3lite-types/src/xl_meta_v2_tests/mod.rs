//! A whole xl.meta: versions added, found, listed, written and loaded back, in the current layout and in the older ones,
//! and what a damaged file does.

mod constants;
mod version_object;
mod older_file;

use constants::{SECOND};
use version_object::{is};
