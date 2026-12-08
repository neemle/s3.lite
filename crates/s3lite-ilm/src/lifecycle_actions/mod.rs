//! The evaluation of lifecycle rules against an object and the expiry actions (they were scanner code of the reference port; the
//! scanner applies them).

#![warn(unused_must_use)]

mod apply_expiry;
mod non_transitioned_expiry;
mod constants;
mod ilm_trace;

pub use apply_expiry::{
    apply_expiry_on_non_transitioned_objects, apply_expiry_on_transitioned_object,
    apply_expiry_rule, apply_transition_rule, eval_action_from_lifecycle,
    eval_action_from_lifecycle_at, ilm_trace_adapter, version_expiry_blocked,
};
pub use non_transitioned_expiry::NonTransitionedExpiry;
pub use constants::{APPLY_ACTIONS_LOG_PREFIX, ILM_PARTIAL, ILM_VERSIONS_REMOVED};
pub use ilm_trace::IlmTrace;
