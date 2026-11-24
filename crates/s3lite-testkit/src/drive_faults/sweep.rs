use crate::drive_faults::{DriveFaults, Op, Rule};
use std::future::Future;
use std::sync::Arc;

impl DriveFaults {
/// Runs the scenario once for each call of `op` it makes on any drive, with that call failing (the others pass), and gives
    /// what each run answered. `set_up` runs before each run with no rule in force, so a scenario that changes the state can
    /// start from the same state again. The sweep ends when a run makes no more calls of `op` than the one that fails.
    pub async fn sweep_calls<S, SetUp, F, Fut, R>(self: &Arc<Self>, op: Op, mut set_up: S, mut scenario: F) -> Vec<R>
    where
        S: FnMut() -> SetUp,
        SetUp: Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: Future<Output = R>,
    {
        let mut answers = Vec::new();
        for nth in 0.. {
            self.clear();
            set_up().await;
            let before = self.calls(op);
            self.inject(Rule { drive: None, ..Rule::failing(op, 0) }.after(nth).times(1));
            let answer = scenario().await;
            self.clear();
            if self.calls(op) - before <= nth {
                break;
            }
            answers.push(answer);
        }
        answers
    }
}

impl DriveFaults {
/// Runs the scenario once for each `step`-th call of `op` it makes, with the drives in `drives` (all of them when none)
    /// losing that kind of call from that call on, for `count` calls (for good when none): an outage that begins at the
    /// n-th call (the quorum of a read or a write is lost, not one drive of it), or a blip that goes away again. `set_up`
    /// runs before each run with no rule in force. The sweep ends when a run makes no more calls of `op` than the ones
    /// that pass before the loss. What each run answered is given.
    pub async fn sweep_loss<S, SetUp, F, Fut, R>(self: &Arc<Self>, op: Op, drives: Option<std::ops::Range<usize>>, count: Option<usize>, step: usize, mut set_up: S, mut scenario: F) -> Vec<R>
    where
        S: FnMut() -> SetUp,
        SetUp: Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: Future<Output = R>,
    {
        let mut answers = Vec::new();
        for nth in (0..).step_by(step) {
            self.clear();
            set_up().await;
            let before = self.calls(op);
            let rule = Rule { drive: None, within: drives.clone(), ..Rule::failing(op, 0) }.after(nth);
            self.inject(count.map_or(rule.clone(), |count| rule.times(count)));
            let answer = scenario().await;
            self.clear();
            if self.calls(op) - before <= nth {
                break;
            }
            answers.push(answer);
        }
        answers
    }

/// The same for every drive, for good: [`DriveFaults::sweep_loss`].
    pub async fn sweep_outage<S, SetUp, F, Fut, R>(self: &Arc<Self>, op: Op, step: usize, set_up: S, scenario: F) -> Vec<R>
    where
        S: FnMut() -> SetUp,
        SetUp: Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: Future<Output = R>,
    {
        self.sweep_loss(op, None, None, step, set_up, scenario).await
    }
}
