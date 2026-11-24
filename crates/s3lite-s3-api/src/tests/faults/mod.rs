//! A storage call that fails in the middle of an operation: every operation is run once for each call it makes to the object
//! layer, with that one call failing. Whatever call it is, the answer is a complete S3 reply (the operation went through, or
//! the error document names a code and the request), and what failed leaves nothing half done behind.

mod constants;
mod site;
mod bucket_failing;
mod by_method;
mod by_user;
mod by_variant;
mod failing_storage;
mod start;
mod variants;

mod lock_refused;
mod cors_unavailable;
