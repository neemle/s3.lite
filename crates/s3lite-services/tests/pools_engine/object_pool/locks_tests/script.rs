use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};
use crate::object_pool::locks_tests::step::Step;

/// The steps of the locks by name, and what the locks were asked, in order.
#[derive(Default)]
pub(super) struct Script {
    pub(super) steps: parking_lot::Mutex<HashMap<&'static str, VecDeque<Step>>>,
    pub(super) log: parking_lot::Mutex<Vec<String>>,
}

impl Script {
pub(super) fn new(steps: &[(&'static str, Vec<Step>)]) -> Arc<Script> {
        let script = Script::default();
        for (name, list) in steps {
            script.steps.lock().insert(name, list.iter().copied().collect());
        }
        Arc::new(script)
    }

/// The next step of the lock; a lock that has no step left grants.
    pub(super) fn next(&self, name: &str) -> Step {
        self.steps.lock().get_mut(name).and_then(VecDeque::pop_front).unwrap_or(Step::Grant)
    }

pub(super) fn note(&self, line: String) {
        self.log.lock().push(line);
    }

pub(super) fn log(&self) -> Vec<String> {
        self.log.lock().clone()
    }
}
