#![allow(unused_imports)] #![warn(unused_must_use)]
use prometheus::core::Collector;

/// The process collector of this process (cpu, memory, file descriptors, threads, start time) with `namespace` as the
/// name prefix; `None` where the platform has no `/proc`.
#[cfg(target_os = "linux")]
pub fn process_collector(namespace: &str) -> Option<Box<dyn Collector>> {
    let pid = i32::try_from(std::process::id()).ok()?;
    Some(Box::new(prometheus::process_collector::ProcessCollector::new(pid, namespace)))
}

/// The process collector of this process; `None` where the platform has no `/proc`.
#[cfg(not(target_os = "linux"))]
pub fn process_collector(_namespace: &str) -> Option<Box<dyn Collector>> {
    None
}
