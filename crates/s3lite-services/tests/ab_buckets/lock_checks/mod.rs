//! The Object Lock of buckets and writes: what a bucket configures, what a write may carry, what protects a stored version
//! against deletion and overwrite, and who may change a retention.

mod constants;
mod locked_retention;
mod may_version;
mod lookup;
mod case;

