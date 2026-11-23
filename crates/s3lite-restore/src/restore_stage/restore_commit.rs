use crate::*;
use crate::restore_stage::restore_stage::RestoreStage;
use crate::restore_stage::restore_placed_fn::RestorePlacedFn;

/// A staged copy that a commit publishes: where, what it was staged for and under which options.
pub struct RestoreCommit<'a> {
    pub obj: ObjRef<'a>,
    pub state: &'a RestoreStage,
    pub options: &'a ObjectOptions,
    pub placed: &'a RestorePlacedFn,
}
