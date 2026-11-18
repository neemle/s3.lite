#![warn(unused_must_use)]
use prometheus::core::Collector;

/// The process collector of this process (cpu, memory, file descriptors, threads, start time) with `namespace` as the
/// name prefix.
pub fn process_collector(namespace: &str) -> Box<dyn Collector> {
    // Linux process ids are below 2^22, so the conversion never wraps.
    Box::new(prometheus::process_collector::ProcessCollector::new(std::process::id() as i32, namespace))
}
