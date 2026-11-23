//! The Object Lock state of a version across copies and replicas: which copy of a version wins, how a replicated update is
//! ordered against what is stored, and what an update may never weaken.

mod an_then;
mod lock_stored;
mod constants;
mod seen;

