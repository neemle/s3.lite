//! `iamCache`: the in-memory IAM data behind `IAMStorageAPI::cacheLock`, its membership maps and policy resolution.

mod group_user;
mod session_parent;
mod fake_loader;

pub(crate) use group_user::{group, user, with_index};
pub(crate) use session_parent::session_of;
pub(crate) use fake_loader::FakeLoader;
