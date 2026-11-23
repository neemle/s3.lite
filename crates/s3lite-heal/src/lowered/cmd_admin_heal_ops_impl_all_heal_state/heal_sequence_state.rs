use s3lite_admin_types as admin_types;
use crate::cmd::HealSequenceStatus;
use std::collections::HashMap;
use s3lite_time::Timestamp;

// Fields of healSequence that are guarded by `healSequence.mutex`.
pub struct HealSequenceState {
    // time at which heal sequence has ended
    pub end_time: Option<Timestamp>, // None == zero time

    // heal settings applied to this heal sequence
    pub settings: admin_types::HealOpts,

    // current accumulated status of the heal sequence
    pub current_status: HealSequenceStatus,

    // the last result index sent to client
    pub last_sent_result_index: i64,

    // Number of total items scanned against item type
    pub scanned_items_map: HashMap<admin_types::HealItemType, i64>,

    // Number of total items healed against item type
    pub healed_items_map: HashMap<admin_types::HealItemType, i64>,

    // Number of total items where healing failed against item type
    pub heal_failed_items_map: HashMap<admin_types::HealItemType, i64>,

    // The time of the last scan/heal activity
    pub last_heal_activity: Option<Timestamp>, // None == zero time
}
