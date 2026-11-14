//! Integration tests of the gostd shims that need nothing but this crate (moved from the root `tests/`).
mod csv_writer_quote;
mod duration_signed_diff;
mod golden_msgp_primitives;
mod golden_s2;
#[cfg(feature = "cloud")]
mod vendor_cloud_clients;
