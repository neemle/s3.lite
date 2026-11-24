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
