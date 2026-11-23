//! Objects whose data lives in a tier: they are read from there, and a restore brings the data back or evaluates a query over it.

mod its_tier;
mod tier_upload;
mod constants;

use constants::{RESTORE_ONE_DAY, TRANSITION_NOW};
