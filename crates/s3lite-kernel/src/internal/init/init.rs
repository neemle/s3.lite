//! PORT OF go-src/internal/init/init.go (25 lines)
#![warn(unused_must_use)]

use crate::pkg::envname::WRITE_PROCESS_VALUE;

// Go: func init() -- runs automatically at program start; call this from main.
pub fn init() {
    init_with(|name, value| WRITE_PROCESS_VALUE(name, value.as_ref()));
}

fn init_with(set: impl FnOnce(&str, &str)) {
    // All s3.lite operations must be under UTC.
    set("TZ", "UTC");
}
