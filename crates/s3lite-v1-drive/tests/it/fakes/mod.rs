//! Stand-ins for the format ports, with a fuse that makes the n-th call of them fail. Shared by the unit tests and the
//! integration tests.
#![allow(dead_code, unused_imports)]

mod layout;
mod metadata;
mod oldest;
mod shards;
mod versions;

pub use layout::FakeLayout;
pub use metadata::{FakeMetadata, MOST_VERSIONS, TRANSITION};
pub use oldest::{FakeOldest, OLDEST_TIME};
pub use shards::FakeShards;
pub use versions::{marker, moved_version, object, version};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

pub const SYSTEM: &str = ".test.sys";

/// Armed with `n`, it blows on the call after the next `n`; one that crashes goes on blowing on every call after it.
#[derive(Clone)]
pub struct Fuse(Arc<(AtomicIsize, AtomicBool, AtomicBool)>);

impl Fuse {
    pub fn quiet() -> Self {
        Self(Arc::new((AtomicIsize::new(-1), AtomicBool::new(false), AtomicBool::new(false))))
    }

    pub fn arm(&self, calls: isize) {
        self.0.2.store(false, Ordering::SeqCst);
        self.0.1.store(false, Ordering::SeqCst);
        self.0.0.store(calls, Ordering::SeqCst);
    }

    /// Armed as `arm`, but nothing is called successfully after it blew, as when the process dies.
    pub fn crash(&self, calls: isize) {
        self.arm(calls);
        self.0.2.store(true, Ordering::SeqCst);
    }

    pub fn blows(&self) -> bool {
        if self.0.2.load(Ordering::SeqCst) && self.0.1.load(Ordering::SeqCst) {
            return true;
        }
        if self.0.0.load(Ordering::SeqCst) < 0 {
            return false;
        }
        let now = self.0.0.fetch_sub(1, Ordering::SeqCst) == 0;
        if now {
            self.0.1.store(true, Ordering::SeqCst);
        }
        now
    }

    pub fn blew(&self) -> bool {
        self.0.1.load(Ordering::SeqCst)
    }
}

pub fn hex(id: [u8; 16]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn data_dir_name(byte: u8) -> String {
    format!("dd-{}", hex([byte; 16]))
}
