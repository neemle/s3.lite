use s3lite_types::cmd::StorageError;
use crate::drive_faults::Op;
use crate::drive_faults::DriveHook;

/// What a rule does to the calls it matches.
#[derive(Clone)]
pub struct Rule {
    pub op: Op,
    /// The index of the drive in the order of the endpoints; none for every drive.
    pub drive: Option<usize>,
    /// Only the drives of this range of indexes (one pool of a node of several): none for all of them.
    pub within: Option<std::ops::Range<usize>>,
    /// How many matching calls go through before the rule starts.
    pub skip: usize,
    /// How many matching calls fail.
    pub count: usize,
    /// The real drive applies the call, and the caller is told that it failed.
    pub apply_first: bool,
    pub error: StorageError,
    pub hook: Option<DriveHook>,
    /// Whether the call is refused at all; a rule that does not refuse only runs its hook.
    pub refuses: bool,
    /// The hook runs after the call, which went through, instead of before it.
    pub after_call: bool,
}

impl Rule {
/// Every call of `op` on `drive` fails, for good.
    pub fn failing(op: Op, drive: usize) -> Rule {
        Rule { op, drive: Some(drive), within: None, skip: 0, count: usize::MAX, apply_first: false, error: StorageError::FaultyDisk, hook: None, refuses: true, after_call: false }
    }

/// Every call of `op` on `drive` is applied and reported as failed.
    pub fn answer_lost(op: Op, drive: usize) -> Rule {
        Rule { apply_first: true, ..Rule::failing(op, drive) }
    }

pub fn within(self, drives: std::ops::Range<usize>) -> Rule {
        Rule { drive: None, within: Some(drives), ..self }
    }

pub fn after(self, skip: usize) -> Rule {
        Rule { skip, ..self }
    }

pub fn times(self, count: usize) -> Rule {
        Rule { count, ..self }
    }

/// Only the hook runs, once, before the next call of `op` on `drive`; the call goes through.
    pub fn observing(op: Op, drive: usize, hook: DriveHook) -> Rule {
        Rule { refuses: false, hook: Some(hook), ..Rule::failing(op, drive).times(1) }
    }

/// Only the hook runs, once, after the next call of `op` on `drive`; the answer is held back until the hook is done.
    pub fn answering_late(op: Op, drive: usize, hook: DriveHook) -> Rule {
        Rule { after_call: true, ..Rule::observing(op, drive, hook) }
    }

/// The hook runs on the drive the rule fires on, before the call.
    pub fn with_hook(self, hook: DriveHook) -> Rule {
        Rule { hook: Some(hook), ..self }
    }
}
