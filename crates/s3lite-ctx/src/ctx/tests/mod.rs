//! Behaviour tests of the context.  They are unit tests of the crate (not `tests/`) so that the private node and timer
//! are reachable and a single test binary counts every path.
mod cancel;
mod classify;
mod deadline;
mod timer;
mod values;
