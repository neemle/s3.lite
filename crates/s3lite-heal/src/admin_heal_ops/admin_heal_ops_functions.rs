use s3lite_admin_types as admin_types;
use parking_lot::RwLock as RWMutex;
use crate::cmd::{AppState, HEAL_NOT_STARTED_STATUS, HealDoneCh, HealSequence, HealSequenceState, HealSequenceStatus};
use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use tokio::sync::mpsc;
use crate::admin_heal_ops::heal_sequence_request::HealSequenceRequest;

// Sort by zone, set and disk index
pub fn sort_disks(disks: &mut Vec<admin_types::Disk>) {
    disks.sort_by(|left, right| {
        if left.pool_index != right.pool_index {
            return left.pool_index.cmp(&right.pool_index);
        }
        if left.set_index != right.set_index {
            return left.set_index.cmp(&right.set_index);
        }
        left.disk_index.cmp(&right.disk_index)
    });
}

// The state of a sequence that has not started yet.
fn not_started_state(heal_options: admin_types::HealOpts) -> HealSequenceState {
    HealSequenceState {
        end_time: None,
        settings: heal_options.clone(),
        current_status: HealSequenceStatus {
            summary: HEAL_NOT_STARTED_STATUS.to_string(),
            heal_settings: heal_options,
            ..Default::default()
        },
        last_sent_result_index: 0,
        scanned_items_map: HashMap::new(),
        healed_items_map: HashMap::new(),
        heal_failed_items_map: HashMap::new(),
        last_heal_activity: None,
    }
}

// NewHealSequence - creates healSettings, assumes bucket and
// objPrefix are already validated.
pub fn new_heal_sequence(app: &'static AppState, ctx: Ctx, request: HealSequenceRequest<'_>) -> Arc<HealSequence> {
    let req_info = logger::ReqInfo { remote_host: request.client_addr.to_string(), api: "Heal".to_string(), bucket_name: request.bucket.to_string().into(), ..Default::default() };
    req_info.append_tags("prefix", request.obj_prefix);
    let ctx = logger::set_req_info(&ctx, req_info).child();
    let cancel = ctx.clone();

    let client_token = must_get_uuid();

    let (sender, receiver) = mpsc::channel(1); // TODO(port): unbuffered Go channel; tokio mpsc needs capacity >= 1

    Arc::new(HealSequence {
        bucket: request.bucket.to_string(),
        object: request.obj_prefix.to_string(),
        report_progress: true,
        start_time: utc_now(),
        client_token,
        client_address: request.client_addr.to_string(),
        force_started: request.force_start,
        heal: &app.heal,
        app,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        cancel_ctx: cancel,
        ctx,
        mutex: RWMutex::new(not_started_state(request.heal_options)),
    })
}
