//! What damaged or impossible input does to the xl.meta reads and edits: every step that can fail reports the failure, and
//! the failure of the first step does not hide behind a later one.

mod file_that;
mod shallow_decoder;
