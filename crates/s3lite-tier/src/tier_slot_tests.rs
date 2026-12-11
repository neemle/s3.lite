//! The slot of the tier manager: the concrete manager is read back through it, and a slot that is empty or holds another type panics.
use async_trait::async_trait;
use s3lite_admin_types as admin;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_state::Svc;
use crate::{TierConfigEditing, TierConfigReloading, TierLookup, TierManagerHandle, TierSlot};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_ilm::{ExpiryState, ExpiryStats, IlmSlots};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

mod tier_slot_config;
mod tier_slot_loading;
mod tier_slot_edits;
mod tier_slot_removal;
mod tier_slot_failures;
use tier_slot_config::{config_manager, s3_tier};
use tier_slot_loading::{TierConfigStore};
use tier_slot_failures::{sweeper_for_test};

#[path = "tier_config_layer_tests.rs"]
mod tier_config_layer_fixture;

#[path = "tier_refresh_and_encryption_tests.rs"]
mod tier_refresh_and_encryption_tests;
