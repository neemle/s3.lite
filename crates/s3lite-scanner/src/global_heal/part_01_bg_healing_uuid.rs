use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use crate::HEAL_DELETE_DANGLING;
use crate::HEAL_NOT_STARTED_STATUS;
use std::collections::HashMap;
use crate::HealDoneCh;
use crate::HealSequence;
use crate::HealSequenceState;
use crate::HealSequenceStatus;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_service_core::cmd::done;
use crate::sort_disks;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_config::internal::config::storageclass;
use crate::internal::logger;
use tokio::sync::mpsc;

pub const BG_HEALING_UUID: &str = "0000-0000-0000-0000";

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

// The state of a background healing sequence that has not started.
fn background_heal_state() -> HealSequenceState {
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

// getLocalBackgroundHealStatus will return the heal status of the local node
pub async fn get_local_background_heal_status(heal: &HealState, ctx: &Ctx, object_layer: Option<Arc<dyn ObjectLayer>>) -> (admin_types::BgHealState, bool) {
    let Some(sequence) = heal.background_heal_state.get_heal_sequence_by_token(BG_HEALING_UUID).0 else {
        return (admin_types::BgHealState::default(), false);
    };

    let mut status = admin_types::BgHealState {
        scanned_items_count: sequence.get_scanned_items_count(),
        ..Default::default()
    };

    let Some(object_layer) = object_layer else {
        let healing = heal.background_heal_state.get_local_healing_disks();
        status.heal_disks.extend(healing.values().map(|disk| disk.endpoint.clone()));
        return (status, true);
    };

    let storage_info = object_layer.local_storage_info(ctx, true).await;

    let mut disks_by_set: HashMap<String, Vec<admin_types::Disk>> = HashMap::new();
    for disk in &storage_info.disks {
        let set_id = format!("{}-{}", disk.pool_index, disk.set_index);
        disks_by_set.entry(set_id).or_default().push(disk.clone());
    }

    for (set_id, disks) in &disks_by_set {
        status.heal_disks.extend(disks.iter().filter(|disk| disk.healing).map(|disk| disk.endpoint.clone()));
        status.sets.push(set_status(set_id, disks));
    }
    status.sets.sort_by(|left, right| left.id.cmp(&right.id));

    let backend_info = object_layer.backend_info();
    status.sc_parity = HashMap::new();
    status.sc_parity.insert(storageclass::STANDARD.to_string(), backend_info.standard_sc_parity as usize);
    status.sc_parity.insert(storageclass::RRS.to_string(), backend_info.rrsc_parity as usize);

    (status, true)
}

// The status of one erasure set from its drives, which are never empty.
fn set_status(set_id: &str, disks: &[admin_types::Disk]) -> admin_types::SetStatus {
    let mut status = admin_types::SetStatus {
        id: set_id.to_string(),
        set_index: disks[0].set_index,
        pool_index: disks[0].pool_index,
        ..Default::default()
    };
    for disk in disks {
        status.disks.push(disk.clone());
        if disk.healing {
            status.heal_status = "Healing".to_string();
            status.heal_priority = "high".to_string();
        }
    }
    sort_disks(&mut status.disks);
    status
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
