//! Transition of objects to a tier and back: the transition itself, the read of a transitioned object, the workers of the
//! transitions, the expiry of transitioned objects and the checks of the tiers a lifecycle names.

mod object_tier;
mod tier_data;

use object_tier::{audit_of, data, eventually, expire_after_a_day, old_options, read_object, remote_objects, tiered_server, transition_event, transitioned};
