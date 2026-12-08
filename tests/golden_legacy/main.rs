//! DOS-83 M2b: legacy data-usage caches V2..V7 and header/meta format 3 of xl.meta.
//!
//! No reference-written fixture of these exists in the reference tree (only data-usage-v9 and the format 1.2/2
//! xl.meta files), so the byte vectors below are DERIVED, not reference-captured: they are built here with a
//! minimal independent msgpack writer from the msgp spec and the struct field order (`dataUsageEntryV2..V7`,
//! `xlMetaV2VersionHeader`, `xlMetaV2DeleteMarker`, `AppendTo` ), and the expected signatures come from the
//! xxh64 crate, not from the code under test.

#[path = "../vendor_fixture/mod.rs"]
mod vendor_fixture;
mod cache_legacy;
mod header_assert;
mod constants;
mod v7_entry;

