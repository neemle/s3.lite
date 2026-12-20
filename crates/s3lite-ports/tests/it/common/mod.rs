//! In-memory test doubles of the port traits, written against the public API of `s3lite-ports` only. Every method a
//! test does not need answers with a descriptive error (`unsupported`), so a test that wanders off the covered subset
//! fails loudly instead of observing a made-up value.

#![allow(dead_code, unused_imports, unused_variables)]

mod unsupported_ctx;
mod fake_storage;
mod fake_rw_locker;
mod fake_object_layer;
mod broken_reader;
mod fake_warm_backend;
mod fake_iam_store;
mod fake_net_locker;
mod original_records;

pub use unsupported_ctx::{ctx, unsupported};
pub use fake_storage::FakeStorage;
pub use fake_rw_locker::FakeRWLocker;
pub use fake_object_layer::FakeObjectLayer;
pub use broken_reader::BrokenReader;
pub use fake_warm_backend::FakeWarmBackend;
pub use fake_iam_store::FakeIamStore;
pub use fake_net_locker::FakeNetLocker;
pub use original_records::OriginalRecords;
