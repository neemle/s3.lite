//! Integration tests of the gostd shims that need nothing but this crate (moved from the root `tests/`).
mod csv_writer_quote;
mod errors_shared_copy;
mod golden_msgp_primitives;
mod golden_s2;
#[cfg(feature = "cloud")]
mod vendor_cloud_clients;
