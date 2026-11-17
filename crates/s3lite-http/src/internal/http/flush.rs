//! PORT OF go-src/internal/http/flush.go (27 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Flush the ResponseWriter.
pub fn Flush(w: &mut dyn ResponseWriter) {
    if let Some(f) = w.as_flusher() {
        f.Flush();
    }
}
