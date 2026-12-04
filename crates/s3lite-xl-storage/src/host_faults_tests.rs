//! The failures of the operating system a unit test makes the drive meet. Each one is an error that the OS can really
//! answer for a call the drive makes, and that the drive cannot be made to meet by a test of the file system alone:
//! the `fstat` of a file that was opened a moment ago (EIO), the descriptor table that is full at the `dup` of a file
//! (EMFILE), a full directory at `rename` (ENOSPC), a drive whose directory vanishes between two stats.
use crate::cmd::OsMetrics;
use crate::host::{OsCall, TraceBus, XlStorageHost};
use parking_lot::Mutex;
use std::sync::Arc;

/// One planned failure: the calls of one kind on a path that contains `path_part` answer `errno`.
struct Planned {
    call: OsCall,
    path_part: String,
    errno: i32,
}

/// The failures a test has planned; shared between the test and the host the drive was opened with, so that a failure
/// can be planned after the drive is open and taken back before the test looks at the result.
#[derive(Clone, Default)]
pub(crate) struct FaultPlan(Arc<Mutex<Vec<Planned>>>);

impl FaultPlan {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// From now on `call` on a path containing `path_part` answers `errno`.
    pub(crate) fn fail(&self, call: OsCall, path_part: &str, errno: i32) {
        self.0.lock().push(Planned { call, path_part: path_part.to_string(), errno });
    }

    /// Takes every planned failure back: the OS answers as it would.
    pub(crate) fn heal(&self) {
        self.0.lock().clear();
    }

    /// What the host answers for `call` on `path`.
    pub(crate) fn answer(&self, call: OsCall, path: &str) -> Option<std::io::Error> {
        let planned = self.0.lock();
        planned.iter().find(|fault| fault.call == call && path.contains(&fault.path_part)).map(|fault| std::io::Error::from_raw_os_error(fault.errno))
    }
}

/// A host that is the default one (a server that runs in CI or not) and answers the failures of its plan.
pub(crate) struct FaultyHost {
    bus: TraceBus,
    os: OsMetrics,
    plan: FaultPlan,
    cicd: bool,
}

impl FaultyHost {
    /// A host of a server that runs in CI (no root-disk check).
    pub(crate) fn in_ci(plan: &FaultPlan) -> Self {
        Self { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default(), plan: plan.clone(), cicd: true }
    }

    /// A host of a server that checks that a drive is not the root disk.
    pub(crate) fn checking_root_disk(plan: &FaultPlan) -> Self {
        Self { cicd: false, ..Self::in_ci(plan) }
    }
}

impl XlStorageHost for FaultyHost {
    fn is_cicd(&self) -> bool {
        self.cicd
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn os_fault(&self, call: OsCall, path: &str) -> Option<std::io::Error> {
        self.plan.answer(call, path)
    }
}
