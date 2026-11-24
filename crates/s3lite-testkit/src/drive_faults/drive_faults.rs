use crate::drive_faults::Op;
use crate::drive_faults::Rule;

/// The rules of a server, shared by all its drives.
#[derive(Default)]
pub struct DriveFaults {
    pub(super) rules: parking_lot::Mutex<Vec<Rule>>,
    /// The number of calls by (drive, kind of call as a number).
    pub(super) calls: parking_lot::Mutex<std::collections::HashMap<(usize, usize), usize>>,
}

impl DriveFaults {
pub fn inject(&self, rule: Rule) {
        self.rules.lock().push(rule);
    }

pub fn clear(&self) {
        self.rules.lock().clear();
    }

/// How many calls of `op` the drives of the server have seen.
    pub fn calls(&self, op: Op) -> usize {
        self.calls.lock().iter().filter(|((_, called), _)| *called == op as usize).map(|(_, count)| *count).sum()
    }

/// How many calls of `op` the drive has seen.
    pub fn calls_on(&self, drive: usize, op: Op) -> usize {
        self.calls.lock().get(&(drive, op as usize)).copied().unwrap_or(0)
    }

/// The outcome of a call: none to let it through, otherwise the rule that fires.
    pub(super) fn fire(&self, drive: usize, op: Op) -> Option<Rule> {
        *self.calls.lock().entry((drive, op as usize)).or_insert(0) += 1;
        let mut rules = self.rules.lock();
        let rule = rules.iter_mut().find(|rule| rule.op == op && rule.drive.is_none_or(|named| named == drive) && rule.within.as_ref().is_none_or(|range| range.contains(&drive)) && rule.count > 0)?;
        if rule.skip > 0 {
            rule.skip -= 1;
            return None;
        }
        rule.count = rule.count.saturating_sub(1);
        Some(rule.clone())
    }
}
