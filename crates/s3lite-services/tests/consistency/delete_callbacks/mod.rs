//! The callbacks of a delete (retention gate, metadata evaluation, Object Lock refusal) run once, against the logical
//! version, before any pool deletes.

mod gate_version;
mod that_version;
