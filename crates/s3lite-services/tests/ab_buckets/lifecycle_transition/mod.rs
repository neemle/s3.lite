//! Transition of objects to a tier and back: the transition itself, the read of a transitioned object, the workers of the
//! transitions, the expiry of transitioned objects and the checks of the tiers a lifecycle names.

mod gaps;
mod object_tier;
mod tier_data;

