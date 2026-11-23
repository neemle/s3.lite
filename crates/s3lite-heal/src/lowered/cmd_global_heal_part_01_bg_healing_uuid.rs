//! Items lowered out of `cmd/global_heal/part_01_bg_healing_uuid` so that the crates form a DAG (services split, phase A).

use crate::prelude::*;
use crate::cmd::*;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use crate::s3_client;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock as PLRwLock;
use parking_lot::RwLock;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::versioning;
use crate::internal::bucket::replication;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::logger;
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::kms;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_urlkit as url;

use crate::cmd::HEAL_DELETE_DANGLING;
use crate::cmd::HEAL_NOT_STARTED_STATUS;
use std::collections::HashMap;
use crate::cmd::HealSequenceState;
use crate::cmd::HealSequenceStatus;
use s3lite_admin_types as admin_types;

// The state of a background healing sequence that has not started.
pub(crate) fn background_heal_state() -> HealSequenceState {
    let settings = admin_types::HealOpts {
        // Remove objects that do not have read-quorum
        remove: HEAL_DELETE_DANGLING,
        ..Default::default()
    };

    HealSequenceState {
        end_time: None,
        settings: settings.clone(),
        current_status: HealSequenceStatus {
            summary: HEAL_NOT_STARTED_STATUS.to_string(),
            heal_settings: settings,
            ..Default::default()
        },
        last_sent_result_index: 0,
        scanned_items_map: HashMap::new(),
        healed_items_map: HashMap::new(),
        heal_failed_items_map: HashMap::new(),
        last_heal_activity: None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct HealEntryResult {
    pub bytes: u64,
    pub success: bool,
    pub skipped: bool,
    pub entry_done: bool,
    pub name: String,
}

impl HealEntryResult {
    // The healing of an entry is over.
    pub fn done(name: String) -> Self {
        HealEntryResult { entry_done: true, name, ..Default::default() }
    }

    pub fn success(bytes: u64) -> Self {
        HealEntryResult { bytes, success: true, ..Default::default() }
    }

    pub fn failure(bytes: u64) -> Self {
        HealEntryResult { bytes, ..Default::default() }
    }

    pub fn skipped(bytes: u64) -> Self {
        HealEntryResult { bytes, skipped: true, ..Default::default() }
    }
}

// NewBgHealSequence creates a background healing sequence
// operation which scans all objects and heal them.
pub fn new_bg_heal_sequence(app: &'static AppState) -> Arc<HealSequence> {
    let req_info = logger::ReqInfo { api: "BackgroundHeal".to_string(), ..Default::default() };
    let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info).child();

    let (sender, receiver) = mpsc::channel(1); // TODO(port): unbuffered Go channel; tokio mpsc needs capacity >= 1

    Arc::new(HealSequence {
        object: String::new(),
        client_address: String::new(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        mutex: parking_lot::RwLock::new(background_heal_state()),
        start_time: utc_now(),
        client_token: BG_HEALING_UUID.to_string(),
        // run-background heal with reserved bucket
        bucket: SYS_RESERVED_BUCKET.to_string(),
        cancel_ctx: ctx.clone(),
        ctx,
        report_progress: false,
        heal: &app.heal,
        app,
    })
}
