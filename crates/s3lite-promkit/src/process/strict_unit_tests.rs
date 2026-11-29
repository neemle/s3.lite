use super::{BoundFactory, INPUTS, Inputs, process_collector};
use prometheus::{IntGauge, Opts, Registry};

struct RestoreInputs(Inputs);

impl Drop for RestoreInputs {
    fn drop(&mut self) {
        INPUTS.set(self.0);
    }
}

#[test]
fn process_collector_registers_the_requested_namespace_with_the_process_id() {
    static FACTORY: BoundFactory<IntGauge> = BoundFactory(|pid, namespace| {
        let gauge = IntGauge::with_opts(Opts::new("pid", "Process identifier").namespace(namespace)).unwrap();
        gauge.set(i64::from(pid));
        gauge
    });
    let _restore = RestoreInputs(INPUTS.replace(Inputs { process_id: || 1234, factory: &FACTORY }));
    let registry = Registry::new();
    registry.register(process_collector("worker")).unwrap();

    let families = registry.gather();
    assert_eq!(families.len(), 1);
    let family = &families[0];
    assert_eq!(family.get_name(), "worker_pid");
    assert_eq!(family.get_help(), "Process identifier");
    assert_eq!(family.get_metric().len(), 1);
    assert_eq!(family.get_metric()[0].get_gauge().get_value(), 1234.0);
}
