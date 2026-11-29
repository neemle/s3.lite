#![warn(unused_must_use)]
use prometheus::core::Collector;
use prometheus::process_collector::ProcessCollector;
use std::cell::Cell;

trait Factory: Sync {
    fn build(&self, pid: i32, namespace: &str) -> Box<dyn Collector>;
}

struct BoundFactory<C>(fn(i32, String) -> C);

impl<C: Collector + 'static> Factory for BoundFactory<C> {
    fn build(&self, pid: i32, namespace: &str) -> Box<dyn Collector> {
        Box::new((self.0)(pid, namespace.to_owned()))
    }
}

#[derive(Clone, Copy)]
struct Inputs {
    process_id: fn() -> u32,
    factory: &'static dyn Factory,
}

static PROCESS_FACTORY: BoundFactory<ProcessCollector> = BoundFactory(ProcessCollector::new::<String>);

thread_local! {
    static INPUTS: Cell<Inputs> = const { Cell::new(Inputs { process_id: std::process::id, factory: &PROCESS_FACTORY }) };
}

/// The process collector of this process (cpu, memory, file descriptors, threads, start time) with `namespace` as the
/// name prefix.
pub fn process_collector(namespace: &str) -> Box<dyn Collector> {
    let inputs = INPUTS.get();
    // Linux process ids are below 2^22, so the conversion never wraps.
    inputs.factory.build((inputs.process_id)() as i32, namespace)
}

#[cfg(test)]
mod strict_unit_tests;
