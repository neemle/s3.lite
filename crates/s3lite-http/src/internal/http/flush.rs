//! PORT OF go-src/internal/http/flush.go (27 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Flush the ResponseWriter.
pub fn Flush(w: &mut dyn ResponseWriter) {
    if let Some(f) = w.as_flusher() {
        f.Flush();
    }
}
