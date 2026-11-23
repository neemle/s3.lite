use serde::{Deserialize, Serialize};

use crate::info::kubernetes_info::LockEntries;
impl std::ops::DerefMut for LockEntries {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl LockEntries {
    /// sort.Sort(lockEntries): by timestamp, oldest first.
    pub fn sort(&mut self) {
        self.0.sort_by_key(|item| item.timestamp);
    }
}

static_str_newtype!(ProfilerType, ["cpu", "cpuio", "mem", "block", "mutex", "trace", "threads", "goroutines"]);

impl From<&str> for ProfilerType {
    fn from(text: &str) -> Self {
        for k in ["cpu", "cpuio", "mem", "block", "mutex", "trace", "threads", "goroutines"] {
            if k == text {
                return ProfilerType(k);
            }
        }
        ProfilerType(Box::leak(text.to_string().into_boxed_str()))
    }
}
impl From<String> for ProfilerType {
    fn from(text: String) -> Self {
        ProfilerType::from(text.as_str())
    }
}

/// ProfilerCPU represents CPU profiler type
pub const PROFILER_CPU: ProfilerType = ProfilerType("cpu");
/// ProfilerCPUIO represents CPU with IO (fgprof) profiler type
pub const PROFILER_CPUIO: ProfilerType = ProfilerType("cpuio");
/// ProfilerMEM represents MEM profiler type
pub const PROFILER_MEM: ProfilerType = ProfilerType("mem");
/// ProfilerBlock represents Block profiler type
pub const PROFILER_BLOCK: ProfilerType = ProfilerType("block");
/// ProfilerMutex represents Mutex profiler type
pub const PROFILER_MUTEX: ProfilerType = ProfilerType("mutex");
/// ProfilerTrace represents Trace profiler type
pub const PROFILER_TRACE: ProfilerType = ProfilerType("trace");
/// ProfilerThreads represents ThreadCreate profiler type
pub const PROFILER_THREADS: ProfilerType = ProfilerType("threads");
/// ProfilerGoroutines represents Goroutine dumps.
pub const PROFILER_GOROUTINES: ProfilerType = ProfilerType("goroutines");
