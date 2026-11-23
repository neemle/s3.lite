//! PORT OF go-src/internal/bucket/lifecycle/lifecycle.go (579 lines)

#![warn(unused_must_use)]

mod lifecycle_event;
mod earliest_event;
mod constants;
mod action;
mod lifecycle;
mod object_opts;
mod event;
mod eval_ctx;
mod rule_flow;

pub(crate) use lifecycle_event::{
    err_lifecycle_bucket_locked, err_lifecycle_duplicate_id, err_lifecycle_no_rule,
    err_lifecycle_too_many_rules, err_xml_not_well_formed,
};
pub use lifecycle_event::{is_zero_time, parse_lifecycle_config, parse_lifecycle_config_with_id, zero_time};
pub use earliest_event::expected_expiry_time;
pub use constants::{
    ACTION_COUNT, DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION,
    DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
    NONE_ACTION, TRANSITION_ACTION, TRANSITION_COMPLETE, TRANSITION_PENDING,
    TRANSITION_VERSION_ACTION,
};
pub use action::Action;
pub use lifecycle::Lifecycle;
pub use object_opts::ObjectOpts;
pub use event::Event;

use lifecycle_event::{collect_rule_events, event_order, restored_expiry_event, rule_covers_prefix, rule_is_active};
use earliest_event::{earliest_event, set_header};
use eval_ctx::{EvalCtx};
use rule_flow::{RuleFlow};
