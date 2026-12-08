use s3lite_admin_types as admin_types;
use parking_lot::RwLock as RWMutex;
use crate::cmd::{
    AppState, HealState,
};
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::lowered::cmd_admin_heal_ops_impl_all_heal_state::heal_done_ch::HealDoneCh;
use crate::lowered::cmd_admin_heal_ops_impl_all_heal_state::heal_sequence_state::HealSequenceState;

// healSequence - state for each heal sequence initiated on the
// server.
pub struct HealSequence {
    // bucket, and object on which heal seq. was initiated
    pub bucket: String,
    pub object: String,

    // Report healing progress
    pub report_progress: bool,

    // time at which heal sequence was started
    pub start_time: Timestamp,

    // Heal client info
    pub client_token: String,
    pub client_address: String,

    // was this heal sequence force started?
    pub force_started: bool,

    // channel signaled by background routine when traversal has
    // completed
    pub traverse_and_heal_done_ch: HealDoneCh,

    // canceler to cancel heal sequence.
    pub cancel_ctx: Ctx,

    // Holds the request-info for logging
    pub ctx: Ctx,

    // used to lock this structure as it is concurrently accessed; the fields that the reference
    // mutates under it (see healSequenceState) are folded into the lock here.
    pub mutex: RWMutex<HealSequenceState>,

    // the heal state whose background routine runs this sequence's tasks
    pub heal: &'static HealState,
    // the state the heal sequence waits on the HTTP load of
    pub app: &'static AppState,
}

impl HealSequence {
// settings - snapshot of the heal settings applied to this heal sequence.
    pub fn settings(&self) -> admin_types::HealOpts {
        self.mutex.read().settings.clone()
    }

// endTime - time at which the heal sequence has ended (None == zero time).
    pub fn end_time(&self) -> Option<Timestamp> {
        self.mutex.read().end_time
    }

// lastHealActivity - time of the last scan/heal activity (None == zero time).
    pub fn last_heal_activity(&self) -> Option<Timestamp> {
        self.mutex.read().last_heal_activity
    }
}
