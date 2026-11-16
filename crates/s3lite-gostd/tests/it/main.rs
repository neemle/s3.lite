//! Integration tests of the gostd shims that need nothing but this crate (moved from the root `tests/`).
mod dnscache_no_runtime;
mod errors_shared_copy;
#[cfg(feature = "cloud")]
mod vendor_cloud_clients;
